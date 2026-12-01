//! Tempo matching: the best of 1×, 2× and ½×, and what the gap allows.

use dj_core::config::TempoMatchConfig;

/// How B's beats map onto A's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TempoMatch {
    /// B beats per A beat (1, 2 or ½).
    pub(crate) beats_ratio: f64,
    /// Relative tempo gap after the mapping: `|B/ratio − A| / A`.
    pub(crate) gap: f64,
}

/// What the tempo gap allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SyncClass {
    /// Beat-sync freely.
    Free,
    /// Beat-sync with a gradual tempo ramp.
    Ramp,
    /// Do not beatmatch.
    Unsynced,
}

/// Best mapping of B's tempo onto A's.
pub(crate) fn match_tempo(a_bpm: f64, b_bpm: f64, cfg: &TempoMatchConfig) -> TempoMatch {
    let ratios: &[f64] = if cfg.consider_half_double {
        &[1.0, 2.0, 0.5]
    } else {
        &[1.0]
    };
    let mut best = TempoMatch {
        beats_ratio: 1.0,
        gap: f64::INFINITY,
    };
    for &r in ratios {
        let gap = ((b_bpm / r) - a_bpm).abs() / a_bpm.max(1e-9);
        // Strictly better only, so 1× wins ties.
        if gap < best.gap - 1e-12 {
            best = TempoMatch {
                beats_ratio: r,
                gap,
            };
        }
    }
    best
}

/// What a gap allows.
pub(crate) fn class(gap: f64, cfg: &TempoMatchConfig) -> SyncClass {
    if gap <= cfg.sync_freely_max {
        SyncClass::Free
    } else if gap <= cfg.sync_with_ramp_max {
        SyncClass::Ramp
    } else {
        SyncClass::Unsynced
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_and_double_time_match_first() {
        let cfg = TempoMatchConfig::default();
        let m = match_tempo(85.0, 170.0, &cfg);
        assert_eq!(m.beats_ratio, 2.0);
        assert!(m.gap < 1e-12);
        let m = match_tempo(174.0, 86.0, &cfg);
        assert_eq!(m.beats_ratio, 0.5);
        assert!((m.gap - 2.0 / 174.0).abs() < 1e-12);
        let m = match_tempo(124.0, 128.0, &cfg);
        assert_eq!(m.beats_ratio, 1.0);
        assert_eq!(class(m.gap, &cfg), SyncClass::Free);
        assert_eq!(
            class(match_tempo(120.0, 130.0, &cfg).gap, &cfg),
            SyncClass::Ramp
        );
        assert_eq!(
            class(match_tempo(100.0, 128.0, &cfg).gap, &cfg),
            SyncClass::Unsynced
        );
    }
}
