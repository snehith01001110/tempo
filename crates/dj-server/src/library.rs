//! The library as the API lists it (`GET /v1/library`).
//!
//! Built once at start-up from the planner's tracks: the library is read at start-up only
//! (ADR 0016), so the API answers from memory without asking the control loop.

use dj_core::analysis::MixCapability;
use dj_core::ids::TrackId;
use dj_planner::{PlanTrack, Planner};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A playable track, with what its analysis says about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryTrack {
    /// Content hash, hex. Commands accept it as the track.
    pub id: String,
    /// File name without extension. Commands accept it (or an unambiguous start of it).
    pub name: String,
    /// Title tag, if the file has one.
    pub title: Option<String>,
    /// Artist tag, if the file has one.
    pub artist: Option<String>,
    /// Length of the audio, in seconds.
    pub duration_s: f64,
    /// Global tempo. `null` when the track has no beat grid (beatless, or analysis failed).
    pub bpm: Option<f64>,
    /// Musical key such as `Am`. `null` for atonal or percussive tracks, or when analysis
    /// failed.
    pub key: Option<String>,
    /// The key's place on the circle of fifths as a key code, in the notation `key_notation`
    /// names: `1m` (A minor) to `12d`. `null` when the key is not known. Read as well from
    /// the field's name before ADR 0041.
    #[serde(alias = "camelot")]
    pub key_code: Option<String>,
    /// The notation of `key_code`.
    pub key_notation: KeyNotation,
    /// Overall energy, 0 to 1. `null` when analysis failed.
    pub energy: Option<f32>,
    /// What the planner may do with the track.
    pub capability: MixCapability,
}

/// A notation for key codes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyNotation {
    /// Open Key: `1d` (C major) to `12d`, `1m` (A minor) to `12m`; one step is a fifth.
    #[default]
    OpenKey,
}

/// `GET /v1/library`: every playable track, by name. Not paginated.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryView {
    /// The set these tracks belong to (as in the status).
    pub session_id: String,
    /// The folder they come from; `null` before a folder is chosen.
    pub folder: Option<String>,
    /// Every playable track, ordered by name.
    pub tracks: Vec<LibraryTrack>,
    /// Whether this build lets the console offer number-and-letter key codes (`8A`) as a way
    /// to show keys. Off in the sellable build (ADR 0041).
    pub letter_key_codes: bool,
    /// Whether this engine is the personal build (`research-models`, ADR 0024): never to be
    /// distributed. The console says so in Health. Absent from older engines: `false`.
    #[serde(default)]
    pub personal_build: bool,
}

/// Lists `tracks` as the planner sees them; `name` gives each track's display name.
pub fn library_tracks(
    tracks: &[PlanTrack],
    planner: &Planner,
    name: impl Fn(TrackId) -> String,
) -> Vec<LibraryTrack> {
    let mut out: Vec<LibraryTrack> = tracks
        .iter()
        .map(|t| {
            let a = t.analysis.as_deref();
            let key = a.and_then(|a| a.key.key);
            LibraryTrack {
                id: t.id.to_string(),
                name: name(t.id),
                title: a.and_then(|a| a.tags.title.clone()),
                artist: a.and_then(|a| a.tags.artist.clone()),
                duration_s: t.duration_s,
                bpm: a.and_then(|a| a.grid.as_ref()).map(|g| g.tempo.bpm),
                key: key.map(|k| k.to_string()),
                key_code: key.map(|k| k.circle_position().open_key()),
                key_notation: KeyNotation::OpenKey,
                energy: a.map(|a| a.energy),
                capability: planner
                    .capability(t.id)
                    .unwrap_or(MixCapability::PlainCrossfadeOnly),
            }
        })
        .collect();
    out.sort_by(|x, y| x.name.cmp(&y.name).then_with(|| x.id.cmp(&y.id)));
    out
}
