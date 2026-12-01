//! Shared evaluation of analysis results against fixture ground truth (M1 acceptance).
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use dj_analysis::Analyzer;
use dj_core::analysis::{TrackAnalysis, TrackTags};
use dj_core::config::{AnalysisConfig, BeatTrackerChoice};
use dj_core::decode::DecodedAudio;
use dj_core::ids::{Digest, TrackId};
use dj_fixtures::{GroundTruth, Rendered};

/// Acceptance thresholds (build brief, milestone M1).
pub(crate) const BPM_TOLERANCE: f64 = 0.001;
pub(crate) const BEAT_TOLERANCE_S: f64 = 0.005;

/// Where model files live for tests: `DJ_MODELS_DIR`, else the repository's `models/`.
pub(crate) fn models_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("DJ_MODELS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"));
    dir.join("mel_spectrogram.onnx").exists().then_some(dir)
}

/// An analyzer forced to the DSP tracker, or using models (`Auto`) when `with_models`.
pub(crate) fn analyzer(with_models: bool, choice: BeatTrackerChoice) -> Analyzer {
    let cfg = AnalysisConfig {
        beat_tracker: if with_models {
            choice
        } else {
            BeatTrackerChoice::Dsp
        },
        ..AnalysisConfig::default()
    };
    let dir = if with_models { models_dir() } else { None };
    Analyzer::new(cfg, dir.as_deref())
}

pub(crate) fn analyze(analyzer: &mut Analyzer, rendered: &Rendered) -> TrackAnalysis {
    let audio = DecodedAudio {
        sample_rate_hz: rendered.truth.sample_rate_hz,
        channels: vec![rendered.left.clone(), rendered.right.clone()],
        gapless_trimmed: true,
        codec: "pcm".to_owned(),
    };
    let id = TrackId(Digest::of_bytes(rendered.truth.name.as_bytes()));
    analyzer
        .analyze_decoded(&audio, TrackTags::default(), id, "fixture")
        .unwrap()
        .0
}

/// How an analysis compares with ground truth.
#[derive(Debug, Clone)]
pub(crate) struct Evaluation {
    pub(crate) name: String,
    pub(crate) tracker: String,
    pub(crate) bpm: f64,
    pub(crate) alt_bpm: Option<f64>,
    pub(crate) bpm_ok: bool,
    /// Beats matched one-to-one inside the truth range.
    pub(crate) beat_count_ok: bool,
    pub(crate) missing: usize,
    pub(crate) extra: usize,
    pub(crate) beat_max_ms: f64,
    pub(crate) beat_mean_signed_ms: f64,
    pub beat_p95_ms: f64,
    pub(crate) downbeats_ok: bool,
    pub(crate) meter_confidence: f32,
    pub(crate) meter_ok: bool,
    pub(crate) grid_stability: f32,
    pub(crate) key_ok: bool,
    pub(crate) key: String,
    pub(crate) boundaries: Vec<i32>,
    pub(crate) boundaries_ok: bool,
    /// The grid is in the fixture's declared alternate tempo octave.
    pub(crate) alt_octave: bool,
    /// The analysis abstained on the downbeat (low meter confidence) instead of answering.
    pub(crate) abstained: bool,
}

impl Evaluation {
    pub(crate) fn passes(&self) -> bool {
        self.bpm_ok
            && self.beat_count_ok
            && self.beat_max_ms <= BEAT_TOLERANCE_S * 1e3
            && self.downbeats_ok
            && self.meter_ok
            && self.key_ok
            && self.boundaries_ok
    }

    pub(crate) fn line(&self) -> String {
        format!(
            "{:24} {:22} bpm {:8.3}{} {} beats {}{:+} max {:5.2} signed {:+5.2} p95 {:5.2} {} db {} meter {:.2}{} stab {:.2} key {:5}{} bounds {:?}{} {}",
            self.name,
            self.tracker,
            self.bpm,
            self.alt_bpm.map_or(String::new(), |a| format!("/{a:.1}")),
            mark(self.bpm_ok),
            if self.beat_count_ok { "=" } else { "≠" },
            self.extra as i64 - self.missing as i64,
            self.beat_max_ms,
            self.beat_mean_signed_ms,
            self.beat_p95_ms,
            mark(self.beat_max_ms <= BEAT_TOLERANCE_S * 1e3),
            mark(self.downbeats_ok),
            self.meter_confidence,
            mark(self.meter_ok),
            self.grid_stability,
            self.key,
            mark(self.key_ok),
            self.boundaries,
            mark(self.boundaries_ok),
            if self.passes() { "PASS" } else { "FAIL" }
        ) + if self.alt_octave { " (alt octave)" } else { "" }
            + if self.abstained {
                " (abstained on downbeats)"
            } else {
                ""
            }
    }
}

fn mark(ok: bool) -> &'static str {
    if ok { "✓" } else { "✗" }
}

/// Meter confidence at or above this counts as "trusted" (planner default).
pub(crate) const METER_TRUSTED: f32 = 0.5;

/// `allow_abstain`: a low meter confidence counts as an acceptable answer on downbeats (the
/// planner then uses unsynced transitions only). Used for the DSP fallback, never for models.
pub(crate) fn evaluate(
    analysis: &TrackAnalysis,
    truth: &GroundTruth,
    allow_abstain: bool,
) -> Evaluation {
    let grid = analysis.grid.as_ref().expect("a grid");
    let constant = truth.spec.tempo.changes.is_empty() && truth.spec.tempo.wobble.is_none();
    let rel = |a: f64, b: f64| (a - b).abs() / b;

    // Tempo.
    let bpm = grid.tempo.bpm;
    let bpm_ok = if constant {
        rel(bpm, truth.bpm) <= BPM_TOLERANCE
            || truth.acceptable_alt_bpm.is_some_and(|alt| {
                rel(bpm, alt) <= BPM_TOLERANCE
                    && grid
                        .tempo
                        .alt_bpm
                        .is_some_and(|a| rel(a, truth.bpm) <= BPM_TOLERANCE)
            })
    } else {
        // Constant-tempo segments must match the true local tempo over their beats.
        grid.segments.iter().filter(|s| s.constant_tempo).all(|s| {
            let (a, b) = (
                grid.beats[s.first_beat as usize].time_s,
                grid.beats[s.last_beat as usize].time_s,
            );
            let local: Vec<f64> = truth
                .beats
                .iter()
                // 10 ms of slack so a grid offset cannot pull in the neighbouring beat.
                .filter(|t| t.time_s >= a - 0.01 && t.time_s < b - 0.01)
                .map(|t| t.bpm)
                .collect();
            local.is_empty()
                || rel(s.bpm, local.iter().sum::<f64>() / local.len() as f64) <= BPM_TOLERANCE
        })
    };

    // In the fixture's declared alternate octave, beats are compared at that ratio.
    let alt_octave = truth
        .acceptable_alt_bpm
        .is_some_and(|alt| rel(bpm, alt) <= BPM_TOLERANCE);
    let ratio = if alt_octave { bpm / truth.bpm } else { 1.0 };

    // Beats: one-to-one inside the truth range.
    let first = truth.beats.first().unwrap().time_s;
    let last = truth.beats.last().unwrap().time_s;
    let half = 30.0 / truth.bpm;
    let in_range: Vec<_> = grid
        .beats
        .iter()
        .filter(|b| b.time_s >= first - half && b.time_s <= last + half)
        .collect();
    let mut errors = Vec::new();
    let mut downbeats_ok = true;
    let mut matched = 0;
    let mut used = vec![false; in_range.len()];
    for tb in &truth.beats {
        let nearest = in_range.iter().enumerate().min_by(|a, b| {
            (a.1.time_s - tb.time_s)
                .abs()
                .total_cmp(&(b.1.time_s - tb.time_s).abs())
        });
        if let Some((i, gb)) = nearest
            && (gb.time_s - tb.time_s).abs() < half
            && !used[i]
        {
            used[i] = true;
            matched += 1;
            errors.push(gb.time_s - tb.time_s);
            if gb.beat_in_bar != tb.beat_in_bar || gb.bar != tb.bar {
                downbeats_ok = false;
            }
        }
    }
    let mut missing = truth.beats.len() - matched;
    let mut extra = in_range.len() - matched;
    if alt_octave {
        // Double time: every true beat present, one extra beat between each pair.
        // Half time: every grid beat a true beat, every other true beat absent.
        let expected = if ratio > 1.0 {
            (truth.beats.len().saturating_sub(1), 0usize)
        } else {
            (0usize, truth.beats.len() / 2)
        };
        let close = |a: usize, b: usize| a.abs_diff(b) <= 2;
        if close(extra, expected.0) && close(missing, expected.1) {
            extra = 0;
            missing = 0;
        }
    }
    let mut abs: Vec<f64> = errors.iter().map(|e| e.abs() * 1e3).collect();
    abs.sort_by(|a, b| a.total_cmp(b));
    let beat_max_ms = abs.last().copied().unwrap_or(f64::INFINITY);
    let beat_p95_ms = abs
        .get(((abs.len() as f64 * 0.95) as usize).min(abs.len().saturating_sub(1)))
        .copied()
        .unwrap_or(f64::INFINITY);
    let beat_mean_signed_ms = errors.iter().sum::<f64>() / errors.len().max(1) as f64 * 1e3;

    let low_expected = truth.expect_low_meter_confidence;
    let abstained = !low_expected && allow_abstain && grid.meter_confidence < METER_TRUSTED;
    let meter_ok = if low_expected {
        grid.meter_confidence < METER_TRUSTED
    } else {
        abstained || grid.meter_confidence >= METER_TRUSTED
    };
    // Downbeat phase is only checked where the meter is determinable and the analysis
    // answered, and bars only exist in the fixture's own octave.
    let downbeats_ok = low_expected || abstained || alt_octave || downbeats_ok;

    let key_ok = analysis.key.key == truth.key;
    let boundaries: Vec<i32> = analysis.sections.iter().map(|s| s.start_bar).collect();
    let boundaries_ok =
        low_expected || abstained || alt_octave || boundaries == truth.boundary_bars;
    Evaluation {
        name: truth.name.clone(),
        tracker: analysis.provenance.beat_tracker.clone(),
        bpm,
        alt_bpm: grid.tempo.alt_bpm,
        bpm_ok,
        beat_count_ok: missing == 0 && extra == 0,
        missing,
        extra,
        beat_max_ms,
        beat_mean_signed_ms,
        beat_p95_ms,
        downbeats_ok,
        meter_confidence: grid.meter_confidence,
        meter_ok,
        grid_stability: grid.grid_stability,
        key_ok,
        key: analysis.key.key.map_or("-".to_owned(), |k| k.to_string()),
        boundaries,
        boundaries_ok,
        alt_octave,
        abstained,
    }
}
