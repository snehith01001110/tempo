//! Library and analysis-worker parameters. Not part of the analysis cache key.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ConfigError;
use super::check::{ensure, in_range};

/// How the library runs analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LibraryConfig {
    /// Number of `dj analyze-worker` processes. 0 means as many as the machine has room for:
    /// half the CPU cores, and no more than fit in its memory beside everything else
    /// ([`LibraryConfig::workers_for`]). While a set plays, one (PF-07).
    pub analysis_workers: u32,
    /// Attempts per track before its analysis is recorded as failed for good (the track then
    /// stays playable with a plain crossfade only).
    pub max_attempts: u32,
    /// A set starts when this many tracks of a newly chosen folder are analysed (or every
    /// track, if the folder has fewer); the rest join the set as they are analysed (PF-03,
    /// ADR 0037). The first tracks are taken in path order, so a folder's first set is the
    /// same every time. Two: the opener is chosen from two, and the set starts in about the
    /// time one track's analysis takes with the machine to itself (cold start ≤ 30 s).
    pub start_after_tracks: u32,
    /// The opening: until this many tracks of a newly chosen folder are analysed, analysis
    /// runs at most two workers (`start_after_tracks` of them), each with its share of every
    /// core, at utility priority even once the set plays, so that the first tracks finish
    /// first and the set's first transitions are chosen from this many (ADR 0037). After it,
    /// the usual rule: one worker at background priority while a set plays, the
    /// memory-sized pool otherwise.
    pub opening_tracks: u32,
    /// While a set plays, its folder is scanned again this often (seconds) for tracks added or
    /// removed: an added track joins the set when its analysis is done, a removed one leaves
    /// it at the next replan (PF-03).
    pub rescan_interval_s: f64,
    /// Stored stems (M10 ST-03).
    pub stems: StemCacheConfig,
}

/// Where separated stems are kept between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StemCacheConfig {
    /// Most disk space the stored stems may take, in GB (10^9 bytes). Over it, the stems of the
    /// tracks used longest ago are deleted (and made again if needed); stems of tracks in the
    /// current plan are never deleted. A 4-minute song's stems take about 100 MB.
    pub cache_gb: f64,
}

impl Default for StemCacheConfig {
    fn default() -> Self {
        Self { cache_gb: 20.0 }
    }
}

impl StemCacheConfig {
    /// The cap in bytes.
    pub fn cap_bytes(&self) -> u64 {
        (self.cache_gb * 1e9) as u64
    }
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            analysis_workers: 0,
            max_attempts: 3,
            start_after_tracks: 2,
            opening_tracks: 8,
            rescan_interval_s: 30.0,
            stems: StemCacheConfig::default(),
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
        )?;
        ensure(
            self.start_after_tracks >= 1,
            "library.start_after_tracks",
            "must be at least 1",
        )?;
        ensure(
            self.opening_tracks >= 1,
            "library.opening_tracks",
            "must be at least 1",
        )?;
        in_range(
            self.rescan_interval_s,
            0.1,
            86_400.0,
            "library.rescan_interval_s",
        )?;
        in_range(
            self.stems.cache_gb,
            0.1,
            100_000.0,
            "library.stems.cache_gb",
        )
    }

    /// Workers to start on a machine with `cores` cores and `memory_bytes` of physical memory
    /// (`None` when unknown): the configured number, or with 0 configured
    /// `min(cores / 2, (memory - RESERVED_MEMORY_BYTES) / WORKER_MEMORY_BYTES)`, at least one
    /// (ADR 0037). On an 8 GB Mac with 8 cores that is 4.
    pub fn workers_for(&self, cores: usize, memory_bytes: Option<u64>) -> usize {
        if self.analysis_workers != 0 {
            return self.analysis_workers as usize;
        }
        let by_cores = cores / 2;
        let by_memory = memory_bytes.map_or(usize::MAX, |m| {
            (m.saturating_sub(RESERVED_MEMORY_BYTES) / WORKER_MEMORY_BYTES) as usize
        });
        by_cores.min(by_memory).max(1)
    }
}

/// Memory one analysis worker may use at most, at any track length up to 15 minutes: the
/// budget `dj bench analysis` checks (PF-02), and the unit [`LibraryConfig::workers_for`]
/// divides the machine's memory by.
pub const WORKER_MEMORY_BYTES: u64 = 700 * 1024 * 1024;

/// Memory left to the system, the engine and the console before analysis workers are counted
/// (ADR 0037).
pub const RESERVED_MEMORY_BYTES: u64 = 3 * 1024 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn workers_fit_the_cores_and_the_memory() {
        let auto = LibraryConfig::default();
        // An 8 GB Mac with 8 cores: (8 - 3) / 0.7 = 7 by memory, 4 by cores.
        assert_eq!(auto.workers_for(8, Some(8 * GB)), 4);
        // The dev Mac: 18 cores, 64 GB.
        assert_eq!(auto.workers_for(18, Some(64 * GB)), 9);
        // Memory decides: 4 GB leaves room for one.
        assert_eq!(auto.workers_for(18, Some(4 * GB)), 1);
        assert_eq!(auto.workers_for(18, Some(5 * GB)), 2);
        // Never none, and unknown memory falls back to the cores.
        assert_eq!(auto.workers_for(1, Some(2 * GB)), 1);
        assert_eq!(auto.workers_for(12, None), 6);
        let fixed = LibraryConfig {
            analysis_workers: 3,
            ..LibraryConfig::default()
        };
        assert_eq!(fixed.workers_for(18, Some(4 * GB)), 3);
    }
}
