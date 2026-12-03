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
pub const STEM_LAYER_VERSION: u32 = 1;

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

    /// The body level of `stem`, if measured.
    pub fn body(&self, stem: Stem) -> Option<f32> {
        self.body_lufs
            .iter()
            .find(|(s, _)| *s == stem)
            .map(|(_, v)| *v)
    }
}
