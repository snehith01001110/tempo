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
use crate::traits::{AnalysisError, BeatTracker, RawBeats};
use crate::{bands, describe, events, key, loudness, mixmap, signal, structure};

/// Version of the analysis code. Bump when results change for the same inputs and config.
pub const ANALYZER_VERSION: u32 = 11;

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

    /// The EQ crossovers the band levels are split at, Hz.
    fn crossovers(&self) -> (f64, f64) {
        (
            self.cfg.mix_map.band_low_mid_hz,
            self.cfg.mix_map.band_mid_high_hz,
        )
    }

    /// Identity of the key detector.
    pub fn key_detector_id(&self) -> String {
        key::key_detector_id(&self.cfg.key)
    }

    /// Decodes and analyzes a file. The file is decoded in pieces into the mono signal and the
    /// loudness meter, so the decoded file is never held whole (PF-02).
    pub fn analyze_file(
        &mut self,
        decoder: &dyn Decoder,
        path: &Path,
        track_id: TrackId,
    ) -> Result<(TrackAnalysis, Diagnostics), AnalysisError> {
        let mut front = Front {
            crossovers: self.crossovers(),
            ..Front::default()
        };
        let mut failed = None;
        let decoded = decoder.decode_pieces(path, &mut |rate, piece| {
            front.push(rate, piece).map_err(|e| {
                failed = Some(e);
                dj_core::decode::DecodeError::Corrupt("analysis stopped".to_owned())
            })
        });
        if let Some(e) = failed {
            return Err(e);
        }
        decoded?;
        let tags = decoder.read_tags(path).unwrap_or_default();
        let untitled = tags.title.is_none();
        let mut out = self.analyze_front(front, tags, track_id, decoder.id())?;
        // No title tag: the file name stands in for the title's words, and for nothing else.
        if untitled && let Some(name) = path.file_stem().and_then(|n| n.to_str()) {
            out.0.title_words = dj_core::words::title_words(&name.replace('_', " "));
        }
        Ok(out)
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
        let mut front = Front {
            channels: audio.channels.len(),
            crossovers: self.crossovers(),
            ..Front::default()
        };
        let channels: Vec<&[f32]> = audio.channels.iter().map(Vec::as_slice).collect();
        front.push(audio.sample_rate_hz, &channels)?;
        self.analyze_front(front, tags, track_id, decoder_id)
    }

    fn analyze_front(
        &mut self,
        front: Front,
        tags: TrackTags,
        track_id: TrackId,
        decoder_id: &str,
    ) -> Result<(TrackAnalysis, Diagnostics), AnalysisError> {
        let source_rate = front.rate;
        let source_channels = front.channels;
        let duration_s = front.mono.len() as f64 / f64::from(source_rate.max(1));
        if duration_s < MIN_DURATION_S {
            return Err(AnalysisError::TooShort {
                seconds: duration_s,
            });
        }
        let rate = self.cfg.sample_rate_hz;
        let band_blocks = front.bands.map(bands::BandMeter::finish);
        let loud = match front.meter {
            Some(m) => m.finish()?,
            None => loudness::Meter::new(source_channels, source_rate)?.finish()?,
        };
        let mono = signal::resample_owned(front.mono, source_rate, rate)?;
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
        // Every stage that reads the signal runs before the beat model, which takes the signal
        // and drops it before it runs: the model's working memory (about half a gigabyte for
        // the full model) is never added to the signal's (PF-02).
        let onset = OnsetEnvelope::new(&mono, rate);
        let harmony = Harmony::new(&mono, rate, &self.cfg.key);
        let attacks = AttackEnvelopes::new(&mono, rate);
        let (raw, tracker_id, model_tempo) = self.track(mono, rate, &onset)?;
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
        let beat_notes = grid.as_ref().map_or_else(Vec::new, |g| {
            harmony.beat_notes(&g.beats.iter().map(|b| b.time_s).collect::<Vec<_>>())
        });
        let (sections, cues, repetition) = match &grid {
            Some(g) => {
                let bars = structure::bars(g, bounds.end_s);
                let beat_times: Vec<f64> = g.beats.iter().map(|b| b.time_s).collect();
                let rhythm = structure::rhythm_counts(&bars, &beat_times, &attacks);
                let boundaries =
                    structure::boundaries(&bars, &onset, &harmony, &rhythm, &self.cfg.structure);
                let sections = describe::sections(&bars, &boundaries, g, &onset, &self.cfg);
                let cues = describe::cues(&sections, g, (bounds.start_s, bounds.end_s), &self.cfg);
                let repetition = structure::repetition(
                    &bars,
                    &onset,
                    &harmony,
                    &rhythm,
                    &sections,
                    &self.cfg.structure,
                );
                (sections, cues, repetition)
            }
            None => (Vec::new(), Vec::new(), None),
        };
        let energy = describe::track_energy(grid.as_ref(), &sections);
        let built = grid.as_ref().and_then(|g| {
            let beat_times: Vec<f64> = g.beats.iter().map(|b| b.time_s).collect();
            mixmap::build(
                g,
                &sections,
                mixmap::Inputs {
                    loudness: &loud,
                    onset: &onset,
                    harmony: &harmony,
                    beat_band_lufs: band_blocks
                        .as_ref()
                        .map_or_else(Vec::new, |b| b.per_beat(&beat_times)),
                    bounds: (bounds.start_s, bounds.end_s),
                    phrase_bars: self.cfg.structure.phrase_bars,
                },
                &self.cfg.mix_map,
            )
            .map(|(map, bar_drums)| {
                // Breakdowns, builds and drops (AN-02), from the same evidence the mix map
                // has, bar by bar.
                let bars = structure::bars(g, bounds.end_s);
                let (evidence, beat_floors) =
                    events::evidence(&bars, &bar_drums, &beat_times, &map.beat_bass_db, &onset);
                let beats: Vec<(f64, i32)> = g.beats.iter().map(|b| (b.time_s, b.bar)).collect();
                let found = events::detect(&evidence, &beats, &beat_floors, &self.cfg.events);
                (map, found)
            })
        });
        let (mix_map, found_events) = match built {
            Some((m, e)) => (Some(m), e),
            None => (None, Vec::new()),
        };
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
            source_sample_rate_hz: source_rate,
            source_channels: source_channels as u16,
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
            repetition,
            events: found_events,
            hook: None,
            beat_notes,
            title_words: Vec::new(),
            character: None,
        };
        let mut analysis = analysis;
        // Section labels and the hook (AN-02, AN-04), without vocal activity: a set's start
        // makes them again when a source knows the vocals (AN-03).
        events::describe(&mut analysis, &self.cfg.events);
        // Identity and what it sounds like (AN-06).
        analysis.title_words = analysis
            .tags
            .title
            .as_deref()
            .map(dj_core::words::title_words)
            .unwrap_or_default();
        analysis.character = Some(crate::character::character(&analysis, &onset));
        Ok((
            analysis,
            Diagnostics {
                onsets,
                model_beats,
            },
        ))
    }

    /// Runs the resolved tracker on `mono` (at `rate`; consumed), falling back to DSP, from
    /// the signal's onset envelope, if a model fails or finds too little.
    fn track(
        &mut self,
        mono: Vec<f32>,
        rate: u32,
        onset: &OnsetEnvelope,
    ) -> Result<(RawBeats, String, bool), AnalysisError> {
        let seconds = mono.len() as f64 / f64::from(rate);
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
            match self.run_model(resolved, mono, rate) {
                Ok((raw, id)) if raw.beats_s.len() >= 8 => return Ok((raw, id, true)),
                Ok(_) => {
                    tracing::debug!("model found too few beats; using the DSP tracker");
                }
                Err(e) => tracing::warn!("beat model failed ({e}); using the DSP tracker"),
            }
        }
        #[cfg(not(feature = "beat-this"))]
        drop(mono);
        let _ = resolved;
        let mut dsp = DspBeatTracker::new(self.cfg.tempo.clone());
        let raw = dsp.track_onset(onset, seconds)?;
        Ok((raw, dsp.id(), false))
    }

    #[cfg(feature = "beat-this")]
    fn run_model(
        &mut self,
        resolved: ResolvedTracker,
        mono: Vec<f32>,
        rate: u32,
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
        let raw = tracker.track_owned(mono, rate)?;
        Ok((raw, tracker.id()))
    }
}

/// What analysis keeps of a file as it decodes: the mono mixdown at the file's rate, the
/// loudness meter and the band meter (which need every channel). Fed in pieces, it holds no
/// stereo copy.
#[derive(Default)]
struct Front {
    /// The file's sample rate (from its first piece).
    rate: u32,
    /// Its channel count.
    channels: usize,
    /// Mean of the channels, at `rate`.
    mono: Vec<f32>,
    meter: Option<loudness::Meter>,
    /// The EQ's crossovers for the band meter, Hz.
    crossovers: (f64, f64),
    /// Band powers per block (AN-01), which also need every channel.
    bands: Option<bands::BandMeter>,
}

impl Front {
    /// Takes the next piece (planar, one slice per channel). The mono mixdown is computed as
    /// [`DecodedAudio::to_mono`] does, sample for sample.
    fn push(&mut self, rate: u32, piece: &[&[f32]]) -> Result<(), AnalysisError> {
        if self.meter.is_none() {
            self.rate = rate;
            self.channels = piece.len();
            self.meter = Some(loudness::Meter::new(piece.len(), rate)?);
            self.bands = Some(bands::BandMeter::new(
                piece.len(),
                rate,
                self.crossovers.0,
                self.crossovers.1,
            ));
        }
        if rate != self.rate || piece.len() != self.channels {
            return Err(AnalysisError::Failed(
                "the sample rate or channel count changed mid-stream".to_owned(),
            ));
        }
        if let Some(m) = self.meter.as_mut() {
            m.push(piece)?;
        }
        if let Some(b) = self.bands.as_mut() {
            b.push(piece)?;
        }
        let n = piece.len().max(1) as f32;
        let frames = piece.first().map_or(0, |c| c.len());
        let start = self.mono.len();
        self.mono.resize(start + frames, 0.0);
        for channel in piece {
            for (m, s) in self.mono[start..].iter_mut().zip(channel.iter()) {
                *m += s / n;
            }
        }
        Ok(())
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
