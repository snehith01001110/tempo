//! Stem-aware data model (ADR 0017).
//!
//! No stem separator ships: the commercial status of the usable pretrained weights is
//! unresolved (ADR 0002). Transitions work with EQ and filters alone; stems, when a separator
//! provides them, add per-stem lanes and vocal activity.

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

/// Keeps separated stems between runs, keyed by track and separator (stems from another
/// separator are a different entry).
pub trait StemStore {
    /// Stored stems, or `None` if this track has not been separated by `separator`.
    fn load(
        &self,
        track: crate::ids::TrackId,
        separator: &str,
    ) -> Result<Option<StemAudio>, StemStoreError>;

    /// Stores stems, replacing any previous entry.
    fn save(
        &self,
        track: crate::ids::TrackId,
        separator: &str,
        stems: &StemAudio,
    ) -> Result<(), StemStoreError>;
}
