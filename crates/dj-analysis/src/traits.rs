//! Swappable analysis components.

use dj_core::analysis::BeatGrid;
use dj_core::decode::{DecodeError, DecodedAudio};
use dj_core::music::KeyEstimate;

/// Mono audio at the analysis sample rate.
#[derive(Clone, Copy, Debug)]
pub struct MonoSignal<'a> {
    /// Sample rate of `samples`.
    pub sample_rate_hz: u32,
    /// Mono samples.
    pub samples: &'a [f32],
}

/// Why an analysis stage failed.
#[derive(Debug, thiserror::Error)]
pub enum AnalysisError {
    /// The file did not decode.
    #[error(transparent)]
    Decode(#[from] DecodeError),
    /// A model file is missing or failed its hash check; the caller falls back to DSP.
    #[error("model unavailable: {0}")]
    ModelUnavailable(String),
    /// Inference or signal processing failed.
    #[error("analysis failed: {0}")]
    Failed(String),
    /// Too little audio to analyze.
    #[error("audio too short: {seconds:.2} s")]
    TooShort {
        /// Length of the audio.
        seconds: f64,
    },
}

/// Beats before grid refinement, as a tracker reports them.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RawBeats {
    /// Beat times in seconds, increasing.
    pub beats_s: Vec<f64>,
    /// For each beat, evidence that it is a downbeat, 0..1. The track-wide downbeat-phase vote
    /// weighs these; it never trusts a single bar.
    pub downbeat_evidence: Vec<f32>,
}

/// Finds beats and downbeat evidence.
///
/// Implementations: Beat This! (ONNX via rten, full and small models) and a DSP tracker (onset
/// autocorrelation plus dynamic programming). Raw output is coarse (model frames are 20 ms);
/// shared refinement turns it into a [`BeatGrid`].
pub trait BeatTracker {
    /// Identity recorded in analysis provenance, e.g. `beat_this_full:5f810deb` or `dsp:1`.
    fn id(&self) -> String;

    /// Tracks beats in `signal`.
    fn track(&mut self, signal: MonoSignal<'_>) -> Result<RawBeats, AnalysisError>;
}

/// Estimates the key.
///
/// The shipping implementation is DSP: harmonic-percussive separation, tuning-corrected chroma
/// and key templates (ADR 0004). It reports no key, rather than a guess, for percussive or
/// atonal material.
pub trait KeyDetector {
    /// Identity recorded in analysis provenance, e.g. `chroma_kk:1`.
    fn id(&self) -> String;

    /// Estimates the key of `signal`. The grid, when present, allows beat-synchronous chroma.
    fn detect(
        &mut self,
        signal: MonoSignal<'_>,
        grid: Option<&BeatGrid>,
    ) -> Result<KeyEstimate, AnalysisError>;
}

/// A section boundary found by structure analysis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boundary {
    /// Bar the boundary sits on (always a downbeat).
    pub bar: i32,
    /// Strength, 0..1.
    pub strength: f32,
}

/// Finds section boundaries on the beat grid.
pub trait StructureAnalyzer {
    /// Identity recorded in analysis provenance.
    fn id(&self) -> String;

    /// Section boundaries in bar order. The first boundary is the first bar of audible content.
    fn boundaries(
        &mut self,
        signal: MonoSignal<'_>,
        grid: &BeatGrid,
    ) -> Result<Vec<Boundary>, AnalysisError>;
}

/// Separated sources of one track.
pub type Stems = dj_core::stems::StemAudio;

/// Separates a track into stems (ADR 0017, 0024).
///
/// Each implementation has an id, declares the stems it really isolates, a grade and whether
/// it may ship ([`dj_core::stems::SeparatorDeclaration`]). Research-only implementations
/// exist only with the `research-models` feature and load their weights through a
/// [`crate::models::ModelStore`] that allows them. No implementation ships in the sellable
/// build today; every transition works without stems.
pub trait StemSeparator {
    /// Identity recorded in provenance and in the stem store's key: the separator's name,
    /// its weights' hash prefix and the version of its own code (e.g. `htdemucs:abaac48b:1`).
    /// Stems made under another id are a different entry.
    fn id(&self) -> String;

    /// What it isolates, its grade, and whether it may ship.
    fn declaration(&self) -> dj_core::stems::SeparatorDeclaration;

    /// Separates `audio`.
    fn separate(&mut self, audio: &DecodedAudio) -> Result<Stems, AnalysisError>;
}
