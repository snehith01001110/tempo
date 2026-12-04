//! Stem-aware data model (ADR 0017, 0024).
//!
//! No stem separator ships in the sellable build: no usable pretrained weights are cleared
//! (ADR 0002, 0024). The personal build may run research-only ones. Transitions work with EQ
//! and filters alone; stems, when a separator provides them, add per-stem lanes and vocal
//! activity.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A separated source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stem {
    /// Drums and percussion.
    Drums,
    /// Bass.
    Bass,
    /// Lead and backing vocals.
    Vocals,
    /// Everything else (harmony, leads, effects).
    Other,
}

impl Stem {
    /// All stems in a fixed order.
    pub const ALL: [Stem; 4] = [Stem::Drums, Stem::Bass, Stem::Vocals, Stem::Other];
}

impl Stem {
    /// Lower-case name, used in file names and lanes.
    pub const fn name(self) -> &'static str {
        match self {
            Stem::Drums => "drums",
            Stem::Bass => "bass",
            Stem::Vocals => "vocals",
            Stem::Other => "other",
        }
    }
}

/// What a separator's stems are good for (ADR 0024).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SeparatorGrade {
    /// Good enough to measure from (activity, levels, notes), not to be heard on its own.
    Analysis,
    /// Good enough to be heard: a stem lane may play it alone or rebalanced.
    Playback,
}

/// What a separator declares about itself (ADR 0024). The planner and the analysis use a
/// separator's output only as far as this says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SeparatorDeclaration {
    /// The stems it really isolates. A stem not listed is never taken from it.
    pub stems: Vec<Stem>,
    /// What its stems are good for.
    pub grade: SeparatorGrade,
    /// Whether it may be part of the sellable build: its code, its weights and its training
    /// data are all cleared. Research-only separators say `false` and exist only in a build
    /// with the `research-models` feature.
    pub may_ship: bool,
}

/// Separated sources of one track, planar per stem, at one sample rate. Summed, the stems
/// reproduce the track (up to the separator's error).
#[derive(Clone, Debug, PartialEq)]
pub struct StemAudio {
    /// Sample rate of every stem.
    pub sample_rate_hz: u32,
    /// Planar channels per stem.
    pub stems: Vec<(Stem, Vec<Vec<f32>>)>,
}

impl StemAudio {
    /// The channels of `stem`, if present.
    pub fn get(&self, stem: Stem) -> Option<&[Vec<f32>]> {
        self.stems
            .iter()
            .find(|(s, _)| *s == stem)
            .map(|(_, c)| c.as_slice())
    }
}

/// Why stems could not be stored or loaded.
#[derive(Debug, thiserror::Error)]
pub enum StemStoreError {
    /// File system failure.
    #[error("stem store: {0}")]
    Io(String),
    /// Stored data is unreadable; it should be separated again.
    #[error("stem store: corrupt entry: {0}")]
    Corrupt(String),
}

/// Keeps separated stems between runs, keyed by track (its content hash) and separator id,
/// which carries the separator's version (stems from another separator are a different entry).
///
/// Vocals, drums and bass are stored; `other` is derived on load as the decoded file minus
/// those three, so the four loaded stems sum to the file exactly (ADR 0024, M10 ST-03).
pub trait StemStore {
    /// The four stems of `track` by `separator`, or `None` if it has not been separated by it
    /// (or was stored in an older format). `mix` is the track as decoded (planar, at
    /// `mix_rate_hz`, the rate the stems were stored at); `other` is `mix` minus the stored
    /// stems. A stored entry whose shape differs from `mix` is [`StemStoreError::Corrupt`].
    fn load(
        &self,
        track: crate::ids::TrackId,
        separator: &str,
        mix_rate_hz: u32,
        mix: &[Vec<f32>],
    ) -> Result<Option<StemAudio>, StemStoreError>;

    /// Stores the vocals, drums and bass of `stems` (at the file's own sample rate), replacing
    /// any previous entry. `other`, if present, is not stored.
    fn save(
        &self,
        track: crate::ids::TrackId,
        separator: &str,
        stems: &StemAudio,
    ) -> Result<(), StemStoreError>;
}

/// Version of what [`StemLayer`] holds and how it is computed. Bump it when either changes:
/// layers of another version are computed again from the stored stems (no separation).
pub const STEM_LAYER_VERSION: u32 = 3;

/// What is measured from a track's stems right after they are stored (ST-04), apart from the
/// beat analysis: it is keyed by the separator, so the beat analysis cache is untouched
/// (ADR 0024). AN-03 and AN-05 add their products here, computed from the stored stems
/// without separating again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StemLayer {
    /// The separator the stems came from (its id, with its version).
    pub separator: String,
    /// [`STEM_LAYER_VERSION`] when it was computed.
    pub version: u32,
    /// The beats it was measured on ([`beats_digest`]): a layer measured on another grid (the
    /// beat analysis was made again) is measured again from the stored stems.
    pub beats: String,
    /// Per stem, in [`Stem::ALL`] order, its loudness on each beat of the track's grid in
    /// LUFS (K-weighted mean square over the beat, channels summed; -70 for silence). A beat
    /// spans from 10 ms before its grid time to 10 ms before the next one's, as the mix map's
    /// band levels do. Same length as the grid's beats.
    pub beat_lufs: Vec<(Stem, Vec<f32>)>,
    /// Per stem, in [`Stem::ALL`] order, its body level: the 90th percentile of its beat
    /// levels, in LUFS. A stem's activity is its level against this (AN-03).
    pub body_lufs: Vec<(Stem, f32)>,
    /// Per stem, in [`Stem::ALL`] order, the share of each beat (0 to 1) in which it sounds:
    /// its 10 ms windows (on the same span as `beat_lufs`) no more than 20 dB under its body
    /// level. A note's release keeps a beat's mean level up; this tells a breath from a held
    /// note (vocal lines, AN-03). Same length as the grid's beats.
    #[serde(default)]
    pub beat_share: Vec<(Stem, Vec<f32>)>,
    /// The vocal stem's notes per beat (TX-07, the mashup map): per beat of the grid, the
    /// stem's chroma (12 pitch classes, C first), one byte each, scaled across the track as
    /// the mix's notes are (AN-05: the 95th percentile of beat peaks reads 255). Empty in
    /// layers before version 3.
    #[serde(default)]
    pub vocal_notes: Vec<[u8; 12]>,
    /// The bass and music stems' notes per beat (their chroma summed), scaled the same way:
    /// what a vocal from another song would sing over (TX-07). Empty before version 3.
    #[serde(default)]
    pub music_notes: Vec<[u8; 12]>,
}

/// A digest of beat times (seconds), naming the grid a [`StemLayer`] was measured on.
pub fn beats_digest(beats: &[f64]) -> String {
    let bytes: Vec<u8> = beats.iter().flat_map(|b| b.to_le_bytes()).collect();
    crate::ids::Digest::of_bytes(&bytes).to_string()
}

impl StemLayer {
    /// The beat levels of `stem`, if measured.
    pub fn beats(&self, stem: Stem) -> Option<&[f32]> {
        self.beat_lufs
            .iter()
            .find(|(s, _)| *s == stem)
            .map(|(_, v)| v.as_slice())
    }

    /// The sounding share of each beat of `stem`, if measured.
    pub fn share(&self, stem: Stem) -> Option<&[f32]> {
        self.beat_share
            .iter()
            .find(|(s, _)| *s == stem)
            .map(|(_, v)| v.as_slice())
    }

    /// The body level of `stem`, if measured.
    pub fn body(&self, stem: Stem) -> Option<f32> {
        self.body_lufs
            .iter()
            .find(|(s, _)| *s == stem)
            .map(|(_, v)| *v)
    }
}

/// Per beat, how active each stem is (0 to 1), from one source (AN-03): the stored stems, Apple's
/// analysis, or our own harmonic-percussive split. A stem the source cannot tell apart is left
/// out (unknown), never guessed: our own split gives no vocals.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Activity {
    /// Where it came from, e.g. `stems:htdemucs:abaac48b:1` (recorded as provenance).
    pub source: String,
    /// What it is good for.
    pub grade: SeparatorGrade,
    /// Per stem it knows, one value per beat of the grid.
    pub stems: Vec<(Stem, Vec<f32>)>,
    /// The vocal lines, when the source knows the vocals; `None` is unknown, empty is none.
    pub vocal_lines: Option<Vec<VocalLine>>,
}

impl Activity {
    /// The activity of `stem` per beat, if the source knows it.
    pub fn stem(&self, stem: Stem) -> Option<&[f32]> {
        self.stems
            .iter()
            .find(|(s, _)| *s == stem)
            .map(|(_, v)| v.as_slice())
    }
}

/// A sung line, snapped to the beats: from the start of `start_beat` to the start of
/// `end_beat` (exclusive).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VocalLine {
    /// Its first beat (index into the grid's beats).
    pub start_beat: u32,
    /// The beat after its last one.
    pub end_beat: u32,
    /// When it starts, seconds.
    pub start_s: f64,
    /// When it ends (where its last beat ends), seconds.
    pub end_s: f64,
}

/// The id of Apple's Music Understanding framework as an activity source (ST-06), with the
/// version of how its answer is stored. Bump the number when [`ActivityFrames`] changes.
pub const SYSTEM_ACTIVITY_SOURCE: &str = "apple-music-understanding:1";

/// Instrument activity over time, as a system analysis reports it (ST-06: Apple's Music
/// Understanding framework, macOS 27 and later), before it is read per beat. Stored once per
/// track and source and not made again when the OS changes, so a library's analysis stays
/// stable; the OS build it came from is kept as provenance. It gives no audio.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityFrames {
    /// [`SYSTEM_ACTIVITY_SOURCE`] when it was made.
    pub source: String,
    /// The operating system's build it was made on (`kern.osversion`, e.g. `26A434`).
    pub os_build: String,
    /// Seconds between frames (the framework reports every 50 ms).
    pub hop_s: f64,
    /// Per stem the framework reports, in [`Stem::ALL`] order, its activity on each frame
    /// from 0 (absent) to 255 (fully active); frame `i` starts at `i * hop_s`.
    pub frames: Vec<(Stem, Vec<u8>)>,
    /// Per stem, in [`Stem::ALL`] order, the spans (start, end, seconds) in which the
    /// framework detected it.
    pub ranges: Vec<(Stem, Vec<(f64, f64)>)>,
}

impl ActivityFrames {
    /// The frames of `stem`, if reported.
    pub fn frames(&self, stem: Stem) -> Option<&[u8]> {
        self.frames
            .iter()
            .find(|(s, _)| *s == stem)
            .map(|(_, v)| v.as_slice())
    }

    /// The detected spans of `stem`, if reported.
    pub fn ranges(&self, stem: Stem) -> Option<&[(f64, f64)]> {
        self.ranges
            .iter()
            .find(|(s, _)| *s == stem)
            .map(|(_, v)| v.as_slice())
    }
}
