//! What screens draw (ADR 0028). Not part of the analysis cache key.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ConfigError;
use super::check::ensure;

/// Waveforms and artwork.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct VisualsConfig {
    /// Audio frames per waveform point: 256 is about 188 points a second at 48 kHz (a
    /// four-minute song is about 45 000 points a lane, 135 KB for three lanes). Part of a
    /// waveform's key.
    pub frames_per_point: u32,
    /// Embedded or folder artwork larger than this is not served, in bytes.
    pub max_art_bytes: u64,
    /// Artwork kept in memory by the API, in bytes.
    pub art_cache_bytes: u64,
}

impl Default for VisualsConfig {
    fn default() -> Self {
        Self {
            frames_per_point: 256,
            max_art_bytes: 8 * 1024 * 1024,
            art_cache_bytes: 64 * 1024 * 1024,
        }
    }
}

impl VisualsConfig {
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        ensure(
            (32..=8192).contains(&self.frames_per_point),
            "visuals.frames_per_point",
            "must be within [32, 8192]",
        )?;
        ensure(
            self.max_art_bytes >= 1024 && self.art_cache_bytes >= self.max_art_bytes,
            "visuals.max_art_bytes",
            "at least 1 KiB, and no more than visuals.art_cache_bytes",
        )
    }
}
