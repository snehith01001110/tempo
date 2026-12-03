//! Beat trackers: a pure-DSP tracker and (feature `beat-this`) the Beat This! model.

use dj_core::config::TempoConfig;

use crate::onset::{ONSET_FPS, OnsetEnvelope};
use crate::traits::{AnalysisError, BeatTracker, MonoSignal, RawBeats};

/// Onset-envelope autocorrelation for tempo plus dynamic-programming beat tracking (Ellis 2007).
///
/// Its beats are coarse (10 ms frames); grid refinement makes them precise. It supplies no
/// downbeat evidence: the grid stage derives that from harmony and drums.
#[derive(Clone, Debug)]
pub struct DspBeatTracker {
    tempo: TempoConfig,
}

impl DspBeatTracker {
    /// Version, part of the tracker id.
    pub const VERSION: u32 = 1;

    /// A tracker using the given tempo range and prior.
    pub fn new(tempo: TempoConfig) -> Self {
        Self { tempo }
    }
}

/// How strongly the DP prefers inter-beat intervals near the tempo period.
const TIGHTNESS: f64 = 100.0;

impl BeatTracker for DspBeatTracker {
    fn id(&self) -> String {
        format!("dsp:{}", Self::VERSION)
    }

    fn track(&mut self, signal: MonoSignal<'_>) -> Result<RawBeats, AnalysisError> {
        let seconds = signal.samples.len() as f64 / f64::from(signal.sample_rate_hz);
        if seconds < 2.0 {
            return Err(AnalysisError::TooShort { seconds });
        }
        let onset = OnsetEnvelope::new(signal.samples, signal.sample_rate_hz);
        self.track_onset(&onset, seconds)
    }
}

impl DspBeatTracker {
    /// [`BeatTracker::track`] from the signal's onset envelope, already computed (the
    /// pipeline has it, and may no longer hold the signal), for a signal `seconds` long.
    pub fn track_onset(
        &mut self,
        onset: &OnsetEnvelope,
        seconds: f64,
    ) -> Result<RawBeats, AnalysisError> {
        if seconds < 2.0 {
            return Err(AnalysisError::TooShort { seconds });
        }
        let Some(bpm) = crate::tempo::estimate(onset, &self.tempo) else {
            return Ok(RawBeats::default());
        };
        let beats = dp_beats(&onset.beat_strength, 60.0 / bpm * ONSET_FPS);
        Ok(RawBeats {
            beats_s: beats.iter().map(|&f| f as f64 / ONSET_FPS).collect(),
            downbeat_evidence: Vec::new(),
        })
    }
}

/// Dynamic-programming beat tracking: maximize onset strength at beats while keeping
/// inter-beat intervals near `period` frames.
// The DP indexes `score` and `back` by frame; explicit indices mirror the recurrence.
#[allow(clippy::needless_range_loop)]
fn dp_beats(strength: &[f32], period: f64) -> Vec<usize> {
    let n = strength.len();
    if n == 0 || period < 2.0 {
        return Vec::new();
    }
    let mut score = vec![0.0f64; n];
    let mut back = vec![usize::MAX; n];
    let lo = (period / 2.0).round() as usize;
    let hi = (2.0 * period).round() as usize;
    for t in 0..n {
        let local = f64::from(strength[t]);
        let mut best = 0.0f64;
        let mut best_prev = usize::MAX;
        if t >= lo {
            let start = t.saturating_sub(hi);
            for prev in start..=t - lo {
                let gap = (t - prev) as f64;
                let penalty = TIGHTNESS * (gap / period).ln().powi(2);
                let candidate = score[prev] - penalty;
                if best_prev == usize::MAX || candidate > best {
                    best = candidate;
                    best_prev = prev;
                }
            }
        }
        if best_prev != usize::MAX && best > 0.0 {
            score[t] = local + best;
            back[t] = best_prev;
        } else {
            score[t] = local;
        }
    }
    // End on the best-scoring frame within the last period.
    let tail_start = n.saturating_sub(period.round() as usize + 1);
    let mut end = tail_start;
    for t in tail_start..n {
        if score[t] > score[end] {
            end = t;
        }
    }
    let mut beats = vec![end];
    let mut cur = end;
    while back[cur] != usize::MAX {
        cur = back[cur];
        beats.push(cur);
    }
    beats.reverse();
    beats
}

#[cfg(feature = "beat-this")]
pub use beat_this_tracker::{BeatThisTracker, BeatThisVariant};

#[cfg(feature = "beat-this")]
mod beat_this_tracker {
    use std::path::Path;

    use beat_this::{BeatThis, RtenRuntime, Runtime};

    use crate::models::ModelStore;
    use crate::traits::{AnalysisError, BeatTracker, MonoSignal, RawBeats};

    type Model = <RtenRuntime as Runtime>::Model;

    /// Which Beat This! checkpoint.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BeatThisVariant {
        /// `final0`: the full-accuracy model.
        Full,
        /// `small1`: the small model used in CI and as a fallback.
        Small,
    }

    impl BeatThisVariant {
        fn manifest_name(self) -> &'static str {
            match self {
                BeatThisVariant::Full => "beat_this_full",
                BeatThisVariant::Small => "beat_this_small",
            }
        }
    }

    /// Beat This! on the pure-Rust rten runtime. Model files are verified against the embedded
    /// manifest before loading.
    pub struct BeatThisTracker {
        inner: BeatThis<Model>,
        id: String,
    }

    impl BeatThisTracker {
        /// Loads and verifies the model files from `store`.
        pub fn load(store: &ModelStore, variant: BeatThisVariant) -> Result<Self, AnalysisError> {
            let mel = store.verified_path("beat_this_mel")?;
            let beat_name = variant.manifest_name();
            let beat = store.verified_path(beat_name)?;
            let sha = store
                .entry(beat_name)
                .map(|e| e.sha256.chars().take(8).collect::<String>())
                .unwrap_or_default();
            let inner =
                BeatThis::new(&RtenRuntime, Path::new(&mel), Path::new(&beat)).map_err(|e| {
                    AnalysisError::ModelUnavailable(format!("loading {beat_name}: {e}"))
                })?;
            Ok(Self {
                inner,
                id: format!("{beat_name}:{sha}"),
            })
        }
    }

    impl BeatTracker for BeatThisTracker {
        fn id(&self) -> String {
            self.id.clone()
        }

        fn track(&mut self, signal: MonoSignal<'_>) -> Result<RawBeats, AnalysisError> {
            let analysis = self
                .inner
                .analyze_audio(signal.samples, signal.sample_rate_hz)
                .map_err(|e| AnalysisError::Failed(format!("beat this: {e}")))?;
            Ok(raw_beats(&analysis))
        }
    }

    impl BeatThisTracker {
        /// [`BeatTracker::track`] taking the signal by value: it is dropped once the model's
        /// input features are made from it, before the model runs, so the signal and the
        /// model's working memory are never held together (PF-02). The result is the same.
        pub fn track_owned(
            &mut self,
            samples: Vec<f32>,
            sample_rate_hz: u32,
        ) -> Result<RawBeats, AnalysisError> {
            let analysis = self
                .inner
                .analyze_owned(samples, sample_rate_hz)
                .map_err(|e| AnalysisError::Failed(format!("beat this: {e}")))?;
            Ok(raw_beats(&analysis))
        }
    }

    /// Beats and their downbeat evidence from the model's output.
    fn raw_beats(analysis: &beat_this::BeatAnalysis) -> RawBeats {
        {
            // Model frames are 50 per second. A beat's downbeat evidence is the strongest
            // downbeat activation within two frames of it.
            let fps = 50.0;
            let logits = &analysis.downbeat_logits;
            let evidence = analysis
                .beats
                .iter()
                .map(|&t| {
                    let c = (f64::from(t) * fps).round() as isize;
                    let max_logit = (c - 2..=c + 2)
                        .filter(|&i| i >= 0 && (i as usize) < logits.len())
                        .map(|i| logits[i as usize])
                        .fold(f32::MIN, f32::max);
                    if max_logit == f32::MIN {
                        0.0
                    } else {
                        1.0 / (1.0 + (-max_logit).exp())
                    }
                })
                .collect();
            RawBeats {
                beats_s: analysis.beats.iter().map(|&t| f64::from(t)).collect(),
                downbeat_evidence: evidence,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dp_follows_a_click_train() {
        let mut strength = vec![0.0f32; 1_000];
        for k in 0..20 {
            strength[30 + k * 48] = 5.0;
        }
        let beats = dp_beats(&strength, 48.0);
        assert!(beats.windows(2).all(|w| (w[1] - w[0]) == 48), "{beats:?}");
        assert_eq!(beats[0] % 48, 30);
    }
}
