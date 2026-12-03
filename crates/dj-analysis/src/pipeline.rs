//! The analysis pipeline: decoded audio in, [`TrackAnalysis`] out.

use std::path::Path;

use dj_core::analysis::{AnalysisProvenance, BeatGrid, TrackAnalysis, TrackTags};
use dj_core::config::{AnalysisConfig, BeatTrackerChoice};
use dj_core::decode::{DecodedAudio, Decoder};
use dj_core::ids::{Digest, TrackId};

use crate::chroma::{Harmony, cosine};
use crate::grid::{GridInput, refine};
use crate::models::ModelStore;
use crate::onset::{AttackEnvelopes, OnsetEnvelope};
use crate::tracker::DspBeatTracker;
use crate::traits::{AnalysisError, BeatTracker, MonoSignal, RawBeats};
use crate::{describe, key, loudness, mixmap, signal, structure};

/// Version of the analysis code. Bump when results change for the same inputs and config.
pub const ANALYZER_VERSION: u32 = 8;

/// Shortest track worth analyzing, in seconds.
const MIN_DURATION_S: f64 = 4.0;

/// Which beat tracker the pipeline uses, resolved from the configuration and the models present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedTracker {
    /// Beat This! full model.
    BeatThisFull,
    /// Beat This! small model.
    BeatThisSmall,
    /// The DSP tracker.
    Dsp,
}

/// Runs the analysis pipeline. Holds loaded models between tracks.
pub struct Analyzer {
    cfg: AnalysisConfig,
    models: Option<ModelStore>,
    /// Beat-model output to use for the next analysis instead of running the model.
    cached_beats: Option<(String, RawBeats)>,
    #[cfg(feature = "beat-this")]
    loaded: Option<(ResolvedTracker, crate::tracker::BeatThisTracker)>,
}

/// Extra results useful for reports but not stored in the library.
pub struct Diagnostics {
    /// Attack time snapped to each grid beat, if any.
    pub onsets: Vec<Option<f64>>,
    /// What the beat model produced (its identity and raw beats), when a model ran or its
    /// cached output was used; `None` when the DSP tracker supplied the beats. Callers may
    /// keep it and give it back with [`Analyzer::use_cached_beats`].
    pub model_beats: Option<(String, RawBeats)>,
    /// The mono analysis signal and its sample rate (for click overlays).
    pub mono: Vec<f32>,
    /// Sample rate of `mono`.
    pub mono_rate: u32,
}

impl Analyzer {
    /// An analyzer with the given configuration; `models_dir` may hold Beat This! files (and,
    /// in the personal build with `analysis.stems.allow_research_models`, research-only ones).
    pub fn new(cfg: AnalysisConfig, models_dir: Option<&Path>) -> Self {
        let allow_research = cfg.stems.allow_research_models;
        Self {
            cfg,
            models: models_dir.map(|d| ModelStore::with_research_models(d, allow_research)),
            cached_beats: None,
            #[cfg(feature = "beat-this")]
            loaded: None,
        }
    }

    /// The configuration.
    pub fn config(&self) -> &AnalysisConfig {
        &self.cfg
    }

    fn model_ok(&self, name: &str) -> bool {
        cfg!(feature = "beat-this") && self.models.as_ref().is_some_and(|m| m.is_available(name))
    }

    /// The tracker that would run now, given the configuration and the model files present.
    pub fn resolved_tracker(&self) -> ResolvedTracker {
        let full = || self.model_ok("beat_this_mel") && self.model_ok("beat_this_full");
        let small = || self.model_ok("beat_this_mel") && self.model_ok("beat_this_small");
        match self.cfg.beat_tracker {
            BeatTrackerChoice::Dsp => ResolvedTracker::Dsp,
            BeatTrackerChoice::BeatThisFull if full() => ResolvedTracker::BeatThisFull,
            BeatTrackerChoice::BeatThisSmall if small() => ResolvedTracker::BeatThisSmall,
            BeatTrackerChoice::Auto if full() => ResolvedTracker::BeatThisFull,
            BeatTrackerChoice::Auto if small() => ResolvedTracker::BeatThisSmall,
            _ => ResolvedTracker::Dsp,
        }
    }

    /// Identity of the tracker that would run now (part of the cache key).
    pub fn beat_tracker_id(&self) -> String {
        match self.resolved_tracker() {
            ResolvedTracker::Dsp => DspBeatTracker::new(self.cfg.tempo.clone()).id(),
            r => {
                let name = if r == ResolvedTracker::BeatThisFull {
                    "beat_this_full"
                } else {
                    "beat_this_small"
                };
                let sha: String = self
                    .models
                    .as_ref()
                    .and_then(|m| m.entry(name))
                    .map(|e| e.sha256.chars().take(8).collect())
                    .unwrap_or_default();
                format!("{name}:{sha}")
            }
        }
    }

    /// Identity of the key detector.
    pub fn key_detector_id(&self) -> String {
        key::key_detector_id(&self.cfg.key)
    }

    /// Decodes and analyzes a file.
    pub fn analyze_file(
        &mut self,
        decoder: &dyn Decoder,
        path: &Path,
        track_id: TrackId,
    ) -> Result<(TrackAnalysis, Diagnostics), AnalysisError> {
        let audio = decoder.decode(path)?;
        let tags = decoder.read_tags(path).unwrap_or_default();
        self.analyze_decoded(&audio, tags, track_id, decoder.id())
    }

    /// Uses `raw`, an earlier output of the beat model `tracker` (its provenance id) on the
    /// same audio, for the next analysis instead of running the model: the model is most of
    /// an analysis' time, and its output does not change when the rest of the analysis does.
    /// Ignored unless `tracker` is the model this analyzer would run.
    pub fn use_cached_beats(&mut self, tracker: String, raw: RawBeats) {
        self.cached_beats = Some((tracker, raw));
    }

    /// Analyzes decoded audio.
    pub fn analyze_decoded(
        &mut self,
        audio: &DecodedAudio,
        tags: TrackTags,
        track_id: TrackId,
        decoder_id: &str,
    ) -> Result<(TrackAnalysis, Diagnostics), AnalysisError> {
        let duration_s = audio.duration_s();
        if duration_s < MIN_DURATION_S {
            return Err(AnalysisError::TooShort {
                seconds: duration_s,
            });
        }
        let rate = self.cfg.sample_rate_hz;
        let mono = signal::resample(&audio.to_mono(), audio.sample_rate_hz, rate)?;
        let loud = loudness::measure(audio)?;
        let bounds = loudness::audible_bounds(&mono, rate, &self.cfg.silence);
        // A fade-out carries on below the silence threshold; its beats are still there.
        let signal_end = loudness::audible_bounds(
            &mono,
            rate,
            &dj_core::config::SilenceConfig {
                threshold_dbfs: loudness::SIGNAL_FLOOR_DBFS,
                ..self.cfg.silence.clone()
            },
        )
        .end_s
        .max(bounds.end_s);
        let onset = OnsetEnvelope::new(&mono, rate);
        let attacks = AttackEnvelopes::new(&mono, rate);
        let harmony = Harmony::new(&mono, rate, &self.cfg.key);

        let signal = MonoSignal {
            sample_rate_hz: rate,
            samples: &mono,
        };
        let (raw, tracker_id, model_tempo) = self.track(signal)?;
        let model_beats = model_tempo.then(|| (tracker_id.clone(), raw.clone()));

        let dsp_evidence = |times: &[f64]| dsp_downbeat_evidence(times, &harmony, &onset);
        let refined = refine(
            &GridInput {
                raw: &raw,
                attacks: &attacks,
                onset: &onset,
                bounds: (bounds.start_s, bounds.end_s),
                signal_end,
                cfg: &self.cfg,
                model_tempo,
            },
            &dsp_evidence,
        );
        let (grid, onsets) = match refined {
            Some(r) => (Some(r.grid), r.onsets),
            None => (None, Vec::new()),
        };

        let key = key::detect(&harmony, &self.cfg.key, grid.as_ref());
        let (sections, cues) = match &grid {
            Some(g) => {
                let bars = structure::bars(g, bounds.end_s);
                let beat_times: Vec<f64> = g.beats.iter().map(|b| b.time_s).collect();
                let rhythm = structure::rhythm_counts(&bars, &beat_times, &attacks);
                let boundaries =
                    structure::boundaries(&bars, &onset, &harmony, &rhythm, &self.cfg.structure);
                let sections = describe::sections(&bars, &boundaries, g, &onset, &self.cfg);
                let cues = describe::cues(&sections, g, (bounds.start_s, bounds.end_s), &self.cfg);
                (sections, cues)
            }
            None => (Vec::new(), Vec::new()),
        };
        let energy = describe::track_energy(grid.as_ref(), &sections);
        let mix_map = grid.as_ref().and_then(|g| {
            mixmap::build(
                g,
                &sections,
                &loud,
                &onset,
                &harmony,
                (bounds.start_s, bounds.end_s),
                &self.cfg.mix_map,
            )
        });
        let provenance = AnalysisProvenance {
            analyzer_version: ANALYZER_VERSION,
            config_fingerprint: self
                .cfg
                .fingerprint()
                .map_err(|e| AnalysisError::Failed(format!("config fingerprint: {e}")))?,
            decoder: decoder_id.to_owned(),
            beat_tracker: tracker_id,
            key_detector: self.key_detector_id(),
        };
        let analysis = TrackAnalysis {
            track_id,
            provenance,
            source_sample_rate_hz: audio.sample_rate_hz,
            source_channels: audio.channels.len() as u16,
            duration_s,
            bounds,
            loudness: loud,
            grid,
            key,
            sections,
            cues,
            energy,
            tags,
            mix_map,
        };
        Ok((
            analysis,
            Diagnostics {
                onsets,
                model_beats,
                mono,
                mono_rate: rate,
            },
        ))
    }

    /// Runs the resolved tracker, falling back to DSP if a model fails or finds too little.
    fn track(&mut self, signal: MonoSignal<'_>) -> Result<(RawBeats, String, bool), AnalysisError> {
        let resolved = self.resolved_tracker();
        if let Some((id, raw)) = self.cached_beats.take()
            && resolved != ResolvedTracker::Dsp
            && self.beat_tracker_id() == id
            && raw.beats_s.len() >= 8
        {
            return Ok((raw, id, true));
        }
        #[cfg(feature = "beat-this")]
        if resolved != ResolvedTracker::Dsp {
            match self.run_model(resolved, signal) {
                Ok((raw, id)) if raw.beats_s.len() >= 8 => return Ok((raw, id, true)),
                Ok(_) => {
                    tracing::debug!("model found too few beats; using the DSP tracker");
                }
                Err(e) => tracing::warn!("beat model failed ({e}); using the DSP tracker"),
            }
        }
        let _ = resolved;
        let mut dsp = DspBeatTracker::new(self.cfg.tempo.clone());
        let raw = dsp.track(signal)?;
        Ok((raw, dsp.id(), false))
    }

    #[cfg(feature = "beat-this")]
    fn run_model(
        &mut self,
        resolved: ResolvedTracker,
        signal: MonoSignal<'_>,
    ) -> Result<(RawBeats, String), AnalysisError> {
        use crate::tracker::{BeatThisTracker, BeatThisVariant};
        let need_load = self.loaded.as_ref().is_none_or(|(r, _)| *r != resolved);
        if need_load {
            let store = self
                .models
                .as_ref()
                .ok_or_else(|| AnalysisError::ModelUnavailable("no model directory".to_owned()))?;
            let variant = if resolved == ResolvedTracker::BeatThisFull {
                BeatThisVariant::Full
            } else {
                BeatThisVariant::Small
            };
            self.loaded = Some((resolved, BeatThisTracker::load(store, variant)?));
        }
        let (_, tracker) = self
            .loaded
            .as_mut()
            .ok_or_else(|| AnalysisError::ModelUnavailable("model not loaded".to_owned()))?;
        let raw = tracker.track(signal)?;
        Ok((raw, tracker.id()))
    }
}

/// Downbeat evidence for beat times from harmony and drums (used when the tracker gives none):
/// chord and bass changes land on downbeats, and the backbeat snare follows them.
fn dsp_downbeat_evidence(times: &[f64], harmony: &Harmony, onset: &OnsetEnvelope) -> Vec<f32> {
    let n = times.len();
    let mut change = vec![0.0f32; n];
    for i in 2..n.saturating_sub(2) {
        let before = (times[i - 2], times[i]);
        let after = (times[i], times[i + 2]);
        let c = 1.0
            - cosine(
                &harmony.chroma_between(before.0, before.1, false),
                &harmony.chroma_between(after.0, after.1, false),
            );
        let b = 1.0
            - cosine(
                &harmony.chroma_between(before.0, before.1, true),
                &harmony.chroma_between(after.0, after.1, true),
            );
        change[i] = 0.5 * c + 0.5 * b;
    }
    let scale = crate::signal::percentile(&change, 95.0).max(1e-6);
    let accent: Vec<f32> = times.iter().map(|&t| onset.peak_near(t, 0.03)).collect();
    let accent_scale = crate::signal::percentile(&accent, 95.0).max(1e-6);
    (0..n)
        .map(|i| {
            let h = (change[i] / scale).min(1.0);
            // A downbeat is usually followed by a stronger (snare) beat.
            let backbeat = if i + 1 < n {
                ((accent[i + 1] - accent[i]) / accent_scale).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (0.8 * h + 0.2 * backbeat).clamp(0.0, 1.0)
        })
        .collect()
}

/// Content hash of a file (its track identity).
pub fn hash_file(path: &Path) -> std::io::Result<TrackId> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(TrackId(Digest::from_bytes(*hasher.finalize().as_bytes())))
}

/// Grid accessor shared by reports.
pub fn grid_of(analysis: &TrackAnalysis) -> Option<&BeatGrid> {
    analysis.grid.as_ref()
}
