//! How well a library is analysed for mixing, in aggregate (no names): how many tracks have
//! steady drums, how many of those can be beat-synced, why the others cannot, and how tempos
//! spread (an octave error shows as a crowded band at half or double the usual tempo).

use std::fmt::Write;

use dj_core::analysis::TrackAnalysis;
use dj_core::config::ConfidenceConfig;
use serde::{Deserialize, Serialize};

/// A track has steady drums when sections with a beat cover at least this share of it.
const STEADY_DRUMS_SHARE: f64 = 0.8;

/// Tempo bands for the spread, BPM (lower bound inclusive).
const TEMPO_BANDS: [(f64, &str); 7] = [
    (0.0, "under 70"),
    (70.0, "70-90"),
    (90.0, "90-110"),
    (110.0, "110-130"),
    (130.0, "130-150"),
    (150.0, "150-170"),
    (170.0, "170 and over"),
];

/// Aggregate analysis figures for a library.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AnalysisSummary {
    /// Tracks analysed.
    pub tracks: usize,
    /// Tracks with a beat grid.
    pub with_grid: usize,
    /// Tracks with steady drums (sections with a beat cover 80 % of them).
    pub steady_drums: usize,
    /// Tracks the planner may beat-sync (grid stability and meter confidence trusted).
    pub sync_capable: usize,
    /// Tracks with steady drums that the planner may beat-sync.
    pub steady_drums_sync_capable: usize,
    /// Tracks with steady drums whose grid stability is below the sync threshold.
    pub steady_drums_low_stability: usize,
    /// Tracks with steady drums whose meter confidence is below the sync threshold.
    pub steady_drums_low_meter: usize,
    /// Tracks with an alternative tempo octave on record.
    pub with_alt_tempo: usize,
    /// Tracks per tempo band.
    pub tempo_bands: Vec<(String, usize)>,
}

fn steady_drums(a: &TrackAnalysis) -> bool {
    let span = (a.bounds.end_s - a.bounds.start_s).max(1e-6);
    let beat: f64 = a
        .sections
        .iter()
        .filter(|s| s.has_beat)
        .map(|s| s.end_s - s.start_s)
        .sum();
    beat / span >= STEADY_DRUMS_SHARE
}

/// Summarizes `analyses` against the planner's sync thresholds.
pub fn summarize_analyses<'a>(
    analyses: impl IntoIterator<Item = &'a TrackAnalysis>,
    cfg: &ConfidenceConfig,
) -> AnalysisSummary {
    let mut s = AnalysisSummary {
        tempo_bands: TEMPO_BANDS
            .iter()
            .map(|(_, name)| ((*name).to_owned(), 0))
            .collect(),
        ..AnalysisSummary::default()
    };
    for a in analyses {
        s.tracks += 1;
        let Some(g) = &a.grid else {
            continue;
        };
        s.with_grid += 1;
        let stable = g.grid_stability >= cfg.min_grid_stability_for_sync;
        let meter = g.meter_confidence >= cfg.min_meter_confidence_for_sync;
        if stable && meter {
            s.sync_capable += 1;
        }
        if steady_drums(a) {
            s.steady_drums += 1;
            if stable && meter {
                s.steady_drums_sync_capable += 1;
            }
            if !stable {
                s.steady_drums_low_stability += 1;
            }
            if !meter {
                s.steady_drums_low_meter += 1;
            }
        }
        if g.tempo.alt_bpm.is_some() {
            s.with_alt_tempo += 1;
        }
        let band = TEMPO_BANDS
            .iter()
            .rposition(|(lo, _)| g.tempo.bpm >= *lo)
            .unwrap_or(0);
        s.tempo_bands[band].1 += 1;
    }
    s
}

/// The summary as text.
pub fn analysis_text(s: &AnalysisSummary) -> String {
    let mut o = String::new();
    let pct = |n: usize, of: usize| {
        if of == 0 {
            0.0
        } else {
            100.0 * n as f64 / of as f64
        }
    };
    let _ = writeln!(
        o,
        "analysis: {} tracks, {} with a grid, {} sync-capable; {} with steady drums, {} of them sync-capable ({:.0} %); not: grid stability {}, meter confidence {}",
        s.tracks,
        s.with_grid,
        s.sync_capable,
        s.steady_drums,
        s.steady_drums_sync_capable,
        pct(s.steady_drums_sync_capable, s.steady_drums),
        s.steady_drums_low_stability,
        s.steady_drums_low_meter
    );
    let bands: Vec<String> = s
        .tempo_bands
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(b, n)| format!("{b}: {n}"))
        .collect();
    let _ = writeln!(
        o,
        "  tempo: {}; {} with an alternative octave on record",
        bands.join(", "),
        s.with_alt_tempo
    );
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_library_has_every_band_and_no_tracks() {
        let s = summarize_analyses(std::iter::empty(), &ConfidenceConfig::default());
        assert_eq!(s.tracks, 0);
        assert_eq!(s.tempo_bands.len(), TEMPO_BANDS.len());
        assert!(analysis_text(&s).contains("0 tracks"));
    }
}
