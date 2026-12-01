//! Library and analysis-worker parameters. Not part of the analysis cache key.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ConfigError;
use super::check::ensure;

/// How the library runs analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LibraryConfig {
    /// Number of `dj analyze-worker` processes. 0 means half the CPU cores (at least one).
    pub analysis_workers: u32,
    /// Attempts per track before its analysis is recorded as failed for good (the track then
    /// stays playable with a plain crossfade only).
    pub max_attempts: u32,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            analysis_workers: 0,
            max_attempts: 3,
        }
    }
}

impl LibraryConfig {
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        ensure(
            self.analysis_workers <= 64,
            "library.analysis_workers",
            "must be at most 64",
        )?;
        ensure(
            self.max_attempts >= 1,
            "library.max_attempts",
            "must be at least 1",
        )
    }

    /// Workers to start on a machine with `cores` cores.
    pub fn workers_for(&self, cores: usize) -> usize {
        if self.analysis_workers == 0 {
            (cores / 2).max(1)
        } else {
            self.analysis_workers as usize
        }
    }
}
