//! Choosing the music folder at run time (ADR 0021).
//!
//! `dj serve` may start without music. A client chooses a folder, by path
//! (`POST /v1/library/folder`) or with the native folder picker on the engine's Mac
//! (`POST /v1/library/pick`); the control loop analyses it in the background and then starts
//! (or replaces) the set. The status reports where that stands ([`LibraryStatus`]).

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

/// `POST /v1/library/folder`: play the music in this folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FolderCommand {
    /// Absolute path of a folder on the engine's machine.
    pub folder: String,
}

/// The answer to choosing a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderAck {
    /// Whether the folder will be analysed and played.
    pub accepted: bool,
    /// The folder, when one was chosen.
    pub folder: Option<String>,
    /// The picker was closed without choosing (not an error).
    pub cancelled: bool,
    /// Human-readable detail.
    pub message: String,
}

impl FolderAck {
    /// A refusal with a reason.
    pub fn refused(folder: Option<String>, message: impl Into<String>) -> Self {
        Self {
            accepted: false,
            folder,
            cancelled: false,
            message: message.into(),
        }
    }
}

/// `POST /v1/play`: play the current folder again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlayCommand {
    /// Continue the stopped set where it stopped (track, position, history, requests) rather
    /// than start a new one.
    #[serde(default)]
    pub resume: bool,
}

/// What a client asks of the music as a whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MusicAction {
    /// Analyse this folder and play it, replacing the current set when ready.
    Load(PathBuf),
    /// Play the current folder again, from the start or resumed.
    Play {
        /// Continue where it stopped.
        resume: bool,
    },
    /// Stop the music; the engine and the API keep running.
    Stop,
}

/// A music action handed to the control loop, with where to send the answer.
#[derive(Debug)]
pub struct MusicRequest {
    /// What is asked.
    pub action: MusicAction,
    /// Reply channel; dropping it answers 503.
    pub reply: oneshot::Sender<FolderAck>,
}

/// Where the music stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LibraryState {
    /// No folder chosen yet: nothing plays.
    #[default]
    Empty,
    /// The folder's first tracks are being analysed (PF-03). A set already playing keeps
    /// playing until the new one starts.
    Analysing,
    /// The folder's set is playing. The rest of the folder may still be analysed: `pending`
    /// says how many tracks, and each joins the set when it is done.
    Ready,
    /// The folder could not be used; `message` says why. A set already playing keeps playing.
    Failed,
    /// Stopped by a client. `POST /v1/play` plays it again or resumes it.
    Stopped,
}

/// The music folder in the status.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryStatus {
    /// The folder chosen last (being analysed, playing, or failed).
    pub folder: Option<String>,
    /// Where it stands.
    pub state: LibraryState,
    /// Tracks of the folder still to analyse, once known: before the set starts, and while it
    /// plays (they join it as they are done).
    pub pending: Option<u32>,
    /// While the set has not started: how many more tracks must be analysed before it starts
    /// (`library.start_after_tracks` in all, PF-03), once known.
    #[serde(default)]
    pub starts_after: Option<u32>,
    /// With `starts_after`: about how many seconds until the set starts, once it can be
    /// estimated.
    #[serde(default)]
    pub starts_in_s: Option<f64>,
    /// Tracks the playing set chooses from: it grows as the folder's analysis finishes.
    #[serde(default)]
    pub pool: Option<u32>,
    /// Why it failed, or other detail.
    pub message: Option<String>,
    /// Tracks of the playing set analysed without the beat model (with the signal-processing
    /// fallback): they are rarely fit for beat-matched blends. Zero when the model was used.
    pub without_beat_model: u32,
    /// The heavy jobs the engine runs beside the music (analysis, measuring, ...), in order of
    /// right of way: what each does and where it stands (PF-07, ADR 0037). Empty when none.
    #[serde(default)]
    pub work: Vec<WorkView>,
    /// Separated stems of the folder's tracks (ST-04); absent before a folder is chosen.
    #[serde(default)]
    pub stems: Option<StemsView>,
}

/// Where the folder's stems stand (ST-04).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StemsView {
    /// The separator making them (its id, with its version), when this build and its settings
    /// have one.
    pub separator: Option<String>,
    /// Why there are no stems, when there is no separator.
    pub note: Option<String>,
    /// Tracks of the folder whose stems are ready.
    pub ready: u32,
    /// Tracks of the folder.
    pub total: u32,
    /// The track being separated now.
    pub separating: Option<crate::api::TrackView>,
    /// Bytes the stored stems take on disk (every folder's).
    pub cache_bytes: u64,
    /// The store is at its cap (`library.stems.cache_gb`): only the plan and the shortlist are
    /// separated.
    pub full: bool,
}

/// A heavy job of the engine, in words the console can show (PF-07).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkView {
    /// What it does, e.g. "Analysing tracks".
    pub what: String,
    /// Where it stands: "running", "queued" (behind a job with more right of way), "paused
    /// after an underrun" or "paused: memory is short".
    pub state: String,
}

/// Opens a native folder picker on this machine and waits for the person to choose.
/// `Ok(None)` means it was closed without choosing.
///
/// `DJ_FOLDER_PICKER`, when set, is a shell command run instead, whose standard output is the
/// folder (empty for cancel); tests use it.
///
/// # Errors
///
/// When no picker is available or it fails.
pub fn pick_folder() -> Result<Option<PathBuf>, String> {
    let output = if let Ok(cmd) = std::env::var("DJ_FOLDER_PICKER") {
        std::process::Command::new("sh").args(["-c", &cmd]).output()
    } else if cfg!(target_os = "macos") {
        // Quotes and backslashes are dropped, so the name cannot end the AppleScript string.
        let choose = format!(
            "POSIX path of (choose folder with prompt \"Choose a folder of music for {}\" \
             default location (path to music folder))",
            dj_core::PRODUCT_NAME.replace(['"', '\\'], "")
        );
        std::process::Command::new("osascript")
            .args([
                "-e",
                "with timeout of 3600 seconds",
                "-e",
                "tell me to activate",
                "-e",
                &choose,
                "-e",
                "end timeout",
            ])
            .output()
    } else {
        return Err("no folder picker on this platform; send the folder's path instead".into());
    }
    .map_err(|e| format!("could not open the folder picker: {e}"))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        // AppleScript's "User canceled".
        if stderr.contains("-128") {
            return Ok(None);
        }
        return Err(format!("the folder picker failed: {}", stderr.trim()));
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() {
        return Ok(None);
    }
    let path = path.trim_end_matches('/');
    Ok(Some(PathBuf::from(if path.is_empty() {
        "/"
    } else {
        path
    })))
}
