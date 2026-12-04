//! Analysis parameters. Everything here is part of the analysis cache key.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ConfigError;
use super::check::{ensure, in_range};
use crate::ids::Digest;

/// Parameters that change analysis results.
///
/// [`AnalysisConfig::fingerprint`] hashes all of them into the analysis cache key, so changing
/// any value here re-analyzes the library. Parameters that only affect planning or playback do
/// not belong here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AnalysisConfig {
    /// Sample rate every track is resampled to before analysis, so results do not depend on the
    /// file's native rate.
    pub sample_rate_hz: u32,
    /// Leading and trailing silence detection.
    pub silence: SilenceConfig,
    /// Which beat tracker produces the raw beats that the grid refinement starts from.
    pub beat_tracker: BeatTrackerChoice,
    /// Tempo range and tempo-octave (half/double) resolution.
    pub tempo: TempoConfig,
    /// Beat-grid refinement: onset snapping and line fitting.
    pub grid: GridConfig,
    /// Meter and downbeat phase.
    pub meter: MeterConfig,
    /// Key detection.
    pub key: KeyConfig,
    /// Section and phrase boundaries.
    pub structure: StructureConfig,
    /// Per-section descriptors (`has_beat`, `has_bass`, energy).
    pub descriptors: DescriptorConfig,
    /// Mix-in and mix-out cue candidates.
    pub cues: CueConfig,
    /// The mix map: level beat by beat, how a track opens and ends, mix points (M8, TR-08).
    pub mix_map: MixMapConfig,
    /// Breakdowns, builds, drops, section labels and the hook (AN-02, AN-04).
    pub events: EventsConfig,
    /// Stem separation: which separator runs and whether research-only models may (ADR 0024).
    /// Not part of [`AnalysisConfig::fingerprint`]: stems and what is computed from them are
    /// keyed by the separator's id and version, so the beat analysis is never redone because
    /// of a setting here.
    pub stems: StemsConfig,
}

impl Default for AnalysisConfig {
    fn default() -> Self {
        Self {
            sample_rate_hz: 44_100,
            silence: SilenceConfig::default(),
            beat_tracker: BeatTrackerChoice::Auto,
            tempo: TempoConfig::default(),
            grid: GridConfig::default(),
            meter: MeterConfig::default(),
            key: KeyConfig::default(),
            structure: StructureConfig::default(),
            descriptors: DescriptorConfig::default(),
            cues: CueConfig::default(),
            mix_map: MixMapConfig::default(),
            events: EventsConfig::default(),
            stems: StemsConfig::default(),
        }
    }
}

impl AnalysisConfig {
    /// A stable hash of every analysis parameter, used in the analysis cache key.
    ///
    /// Two configurations have the same fingerprint exactly when they serialize identically
    /// apart from [`AnalysisConfig::stems`], which keys its own layer (ADR 0024). The hash is
    /// taken over the JSON value with its keys in sorted order.
    pub fn fingerprint(&self) -> Result<Digest, serde_json::Error> {
        let mut value = serde_json::to_value(self)?;
        if let Some(fields) = value.as_object_mut() {
            fields.remove("stems");
        }
        let bytes = serde_json::to_vec(&value)?;
        Ok(Digest::of_bytes(&bytes))
    }

    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        ensure(
            (8_000..=192_000).contains(&self.sample_rate_hz),
            "analysis.sample_rate_hz",
            "must be within 8000..=192000",
        )?;
        in_range(
            f64::from(self.silence.threshold_dbfs),
            -120.0,
            0.0,
            "analysis.silence.threshold_dbfs",
        )?;
        in_range(
            f64::from(self.silence.window_ms),
            1.0,
            1000.0,
            "analysis.silence.window_ms",
        )?;
        let t = &self.tempo;
        in_range(t.min_bpm, 20.0, 400.0, "analysis.tempo.min_bpm")?;
        in_range(t.max_bpm, 20.0, 400.0, "analysis.tempo.max_bpm")?;
        ensure(
            t.max_bpm >= 2.0 * t.min_bpm,
            "analysis.tempo.max_bpm",
            "must be at least twice min_bpm so half and double tempo are both representable",
        )?;
        in_range(
            t.octave_prior_center_bpm,
            t.min_bpm,
            t.max_bpm,
            "analysis.tempo.octave_prior_center_bpm",
        )?;
        in_range(
            t.octave_prior_width_octaves,
            0.1,
            4.0,
            "analysis.tempo.octave_prior_width_octaves",
        )?;
        in_range(
            t.alternate_tempo_min_ratio,
            0.0,
            1.0,
            "analysis.tempo.alternate_tempo_min_ratio",
        )?;
        let g = &self.grid;
        in_range(
            f64::from(g.onset_hop_ms),
            0.1,
            20.0,
            "analysis.grid.onset_hop_ms",
        )?;
        in_range(
            f64::from(g.snap_window_ms),
            1.0,
            200.0,
            "analysis.grid.snap_window_ms",
        )?;
        in_range(
            f64::from(g.min_onset_salience),
            0.0,
            1.0,
            "analysis.grid.min_onset_salience",
        )?;
        in_range(
            f64::from(g.outlier_ms),
            0.1,
            100.0,
            "analysis.grid.outlier_ms",
        )?;
        in_range(
            f64::from(g.segment_max_residual_ms),
            0.1,
            50.0,
            "analysis.grid.segment_max_residual_ms",
        )?;
        ensure(
            g.segment_min_beats >= 4,
            "analysis.grid.segment_min_beats",
            "must be at least 4",
        )?;
        ensure(
            (2..=12).contains(&self.meter.beats_per_bar),
            "analysis.meter.beats_per_bar",
            "must be within 2..=12",
        )?;
        in_range(
            f64::from(self.meter.min_bar_confidence),
            0.0,
            1.0,
            "analysis.meter.min_bar_confidence",
        )?;
        in_range(
            f64::from(self.meter.min_vote_margin),
            0.0,
            1.0,
            "analysis.meter.min_vote_margin",
        )?;
        let k = &self.key;
        ensure(
            k.hpss_time_kernel_frames % 2 == 1,
            "analysis.key.hpss_time_kernel_frames",
            "must be odd",
        )?;
        ensure(
            k.hpss_freq_kernel_bins % 2 == 1,
            "analysis.key.hpss_freq_kernel_bins",
            "must be odd",
        )?;
        ensure(
            k.chroma_min_hz > 0.0 && k.chroma_min_hz < k.chroma_max_hz,
            "analysis.key.chroma_min_hz",
            "must be positive and below chroma_max_hz",
        )?;
        in_range(
            f64::from(k.min_harmonic_ratio),
            0.0,
            1.0,
            "analysis.key.min_harmonic_ratio",
        )?;
        ensure(
            (1..=64).contains(&k.window_bars),
            "analysis.key.window_bars",
            "must be within 1..=64",
        )?;
        in_range(f64::from(k.window_s), 2.0, 120.0, "analysis.key.window_s")?;
        let s = &self.structure;
        ensure(
            s.phrase_bars >= 1,
            "analysis.structure.phrase_bars",
            "must be at least 1",
        )?;
        for (value, field) in [
            (
                s.prior_multiple_of_8,
                "analysis.structure.prior_multiple_of_8",
            ),
            (
                s.prior_multiple_of_4,
                "analysis.structure.prior_multiple_of_4",
            ),
            (s.prior_other, "analysis.structure.prior_other"),
            (
                s.boundary_threshold,
                "analysis.structure.boundary_threshold",
            ),
            (
                s.repeat_min_similarity,
                "analysis.structure.repeat_min_similarity",
            ),
        ] {
            in_range(f64::from(value), 0.0, 1.0, field)?;
        }
        ensure(
            s.novelty_kernel_bars >= 1,
            "analysis.structure.novelty_kernel_bars",
            "must be at least 1",
        )?;
        ensure(
            s.min_section_bars >= 1,
            "analysis.structure.min_section_bars",
            "must be at least 1",
        )?;
        let d = &self.descriptors;
        in_range(
            f64::from(d.low_band_max_hz),
            20.0,
            500.0,
            "analysis.descriptors.low_band_max_hz",
        )?;
        in_range(
            f64::from(d.has_beat_min_periodicity),
            0.0,
            1.0,
            "analysis.descriptors.has_beat_min_periodicity",
        )?;
        ensure(
            d.vocal_share_silent >= 0.0
                && d.vocal_share_silent < d.vocal_share_full
                && d.vocal_share_full <= 1.0,
            "analysis.descriptors.vocal_share_silent",
            "need 0 <= vocal_share_silent < vocal_share_full <= 1",
        )?;
        ensure(
            (1..=64).contains(&self.stems.threads),
            "analysis.stems.threads",
            "must be within 1..=64",
        )?;
        ensure(
            matches!(
                self.stems.separator.as_str(),
                "htdemucs" | "folder" | "none"
            ),
            "analysis.stems.separator",
            "must be htdemucs, folder or none",
        )?;
        let act = &self.stems.activity;
        ensure(
            act.full_below_body_db >= 0.0 && act.full_below_body_db < act.silent_below_body_db,
            "analysis.stems.activity.full_below_body_db",
            "need 0 <= full_below_body_db < silent_below_body_db",
        )?;
        in_range(
            f64::from(act.line_on),
            0.01,
            1.0,
            "analysis.stems.activity.line_on",
        )?;
        ensure(
            act.line_min_beats >= 1,
            "analysis.stems.activity.line_min_beats",
            "must be at least 1",
        )?;
        ensure(
            self.stems.separator != "folder" || self.stems.folder.is_some(),
            "analysis.stems.folder",
            "the folder separator needs a folder",
        )?;
        let m = &self.mix_map;
        ensure(
            (1..=32).contains(&m.point_every_bars),
            "analysis.mix_map.point_every_bars",
            "must be within 1..=32",
        )?;
        in_range(m.fade_min_s, 1.0, 120.0, "analysis.mix_map.fade_min_s")?;
        in_range(
            f64::from(m.fade_min_drop_db),
            3.0,
            80.0,
            "analysis.mix_map.fade_min_drop_db",
        )?;
        in_range(
            f64::from(m.fade_min_slope_db_per_s),
            0.05,
            20.0,
            "analysis.mix_map.fade_min_slope_db_per_s",
        )?;
        in_range(
            f64::from(m.fade_min_fit),
            0.0,
            1.0,
            "analysis.mix_map.fade_min_fit",
        )?;
        in_range(
            f64::from(m.quiet_outro_lu),
            0.0,
            40.0,
            "analysis.mix_map.quiet_outro_lu",
        )?;
        in_range(
            f64::from(m.drums_min_strong_share),
            0.0,
            1.0,
            "analysis.mix_map.drums_min_strong_share",
        )?;
        in_range(
            f64::from(m.drums_min_pulse),
            0.0,
            2.0,
            "analysis.mix_map.drums_min_pulse",
        )?;
        in_range(
            f64::from(m.drums_max_low_below_body_db),
            0.0,
            120.0,
            "analysis.mix_map.drums_max_low_below_body_db",
        )?;
        in_range(
            f64::from(m.pitched_min_harmonic_share),
            0.0,
            1.0,
            "analysis.mix_map.pitched_min_harmonic_share",
        )?;
        ensure(
            m.band_low_mid_hz > 20.0 && m.band_low_mid_hz < m.band_mid_high_hz,
            "analysis.mix_map.band_low_mid_hz",
            "must be above 20 Hz and below band_mid_high_hz",
        )?;
        ensure(
            m.band_mid_high_hz < 20_000.0,
            "analysis.mix_map.band_mid_high_hz",
            "must be below 20 kHz",
        )?;
        let ev = &self.events;
        ensure(
            ev.breakdown_min_bars >= 1
                && ev.build_min_bars >= 1
                && ev.rising_build_min_bars >= 2
                && ev.hook_strongest_bars >= 1,
            "analysis.events.breakdown_min_bars",
            "breakdown_min_bars, build_min_bars and hook_strongest_bars must be at least 1, rising_build_min_bars at least 2",
        )?;
        for (value, field) in [
            (ev.low_absent_db, "analysis.events.low_absent_db"),
            (ev.bass_absent_db, "analysis.events.bass_absent_db"),
            (
                ev.drop_bass_within_db,
                "analysis.events.drop_bass_within_db",
            ),
            (ev.drop_min_rise_db, "analysis.events.drop_min_rise_db"),
        ] {
            in_range(f64::from(value), 0.0, 80.0, field)?;
        }
        for (value, field) in [
            (ev.build_min_fit, "analysis.events.build_min_fit"),
            (ev.build_min_rise, "analysis.events.build_min_rise"),
            (ev.hook_unknown_vocal, "analysis.events.hook_unknown_vocal"),
        ] {
            in_range(f64::from(value), 0.0, 1.0, field)?;
        }
        let c = &self.cues;
        in_range(
            f64::from(c.mix_in_region_fraction),
            0.0,
            1.0,
            "analysis.cues.mix_in_region_fraction",
        )?;
        in_range(
            f64::from(c.mix_out_region_fraction),
            0.0,
            1.0,
            "analysis.cues.mix_out_region_fraction",
        )?;
        ensure(
            c.max_candidates_each >= 1,
            "analysis.cues.max_candidates_each",
            "must be at least 1",
        )?;
        Ok(())
    }
}

/// Leading/trailing silence detection. Trimmed bounds are stored; the audio itself is not cut.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SilenceConfig {
    /// A window is silent when its RMS level is below this, in dBFS.
    pub threshold_dbfs: f32,
    /// RMS window length in milliseconds.
    pub window_ms: f32,
}

impl Default for SilenceConfig {
    fn default() -> Self {
        Self {
            threshold_dbfs: -60.0,
            window_ms: 10.0,
        }
    }
}

/// Which beat tracker supplies raw beats and downbeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BeatTrackerChoice {
    /// The full Beat This! model if its file is present and verified, else the small model,
    /// else the DSP tracker. The analysis record stores which one actually ran.
    Auto,
    /// The full Beat This! model (`final0`). Falls back to DSP if unavailable.
    BeatThisFull,
    /// The small Beat This! model (`small1`). Used in CI. Falls back to DSP if unavailable.
    BeatThisSmall,
    /// The pure-DSP tracker (onset autocorrelation plus dynamic programming). Needs no files.
    Dsp,
}

/// Tempo range and tempo-octave resolution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TempoConfig {
    /// Slowest tempo reported, in BPM.
    pub min_bpm: f64,
    /// Fastest tempo reported, in BPM. At least twice `min_bpm`.
    pub max_bpm: f64,
    /// Centre of the log-normal prior that breaks ties between a tempo and its half or double
    /// (85 vs 170 BPM) when the audio evidence is balanced.
    pub octave_prior_center_bpm: f64,
    /// Width (one standard deviation) of that prior, in octaves.
    pub octave_prior_width_octaves: f64,
    /// The half- or double-time alternative is stored as `alt_bpm` when its evidence is at least
    /// this fraction of the chosen tempo's evidence.
    pub alternate_tempo_min_ratio: f64,
}

impl Default for TempoConfig {
    fn default() -> Self {
        Self {
            min_bpm: 55.0,
            max_bpm: 215.0,
            octave_prior_center_bpm: 120.0,
            octave_prior_width_octaves: 0.6,
            alternate_tempo_min_ratio: 0.5,
        }
    }
}

/// Beat-grid refinement.
///
/// Raw beats (from a model at 50 frames per second, or from the DSP tracker) are snapped to a
/// high-resolution onset envelope and then fitted with straight lines where the tempo is stable.
/// The grid is continuous: beats without an onset (breakdowns, beatless intros) are kept, get
/// zero weight in the fit, and are interpolated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GridConfig {
    /// Hop of the high-resolution onset envelope, in milliseconds.
    pub onset_hop_ms: f32,
    /// A raw beat searches for an onset within ± this many milliseconds.
    pub snap_window_ms: f32,
    /// An onset weaker than this fraction of the track's strong onsets does not support a beat;
    /// the beat gets zero weight in the fit.
    pub min_onset_salience: f32,
    /// Beats further than this from the fitted line are excluded from the fit, in milliseconds.
    pub outlier_ms: f32,
    /// A straight-line fit whose RMS residual exceeds this is split into segments (drifting or
    /// changing tempo), in milliseconds.
    pub segment_max_residual_ms: f32,
    /// Shortest run of beats that may form its own fitted segment.
    pub segment_min_beats: u32,
}

impl Default for GridConfig {
    fn default() -> Self {
        Self {
            onset_hop_ms: 1.5,
            snap_window_ms: 35.0,
            min_onset_salience: 0.15,
            outlier_ms: 12.0,
            segment_max_residual_ms: 2.0,
            segment_min_beats: 16,
        }
    }
}

/// Meter and downbeat phase.
///
/// Downbeat phase is decided once per track by a confidence-weighted vote across all bars and
/// carried through sections where the tracker is unsure (kick-only intros and outros). A weak
/// vote yields a low `meter_confidence`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MeterConfig {
    /// Assumed beats per bar. Tracks that do not fit get low `meter_confidence`.
    pub beats_per_bar: u8,
    /// Bars whose downbeat evidence is below this do not vote on the phase.
    pub min_bar_confidence: f32,
    /// Winning phase's share of the vote minus the runner-up's share, below which the vote is
    /// weak and `meter_confidence` is low.
    pub min_vote_margin: f32,
}

impl Default for MeterConfig {
    fn default() -> Self {
        Self {
            beats_per_bar: 4,
            min_bar_confidence: 0.2,
            min_vote_margin: 0.3,
        }
    }
}

/// Key profile used to score chroma against the 24 keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyProfile {
    /// Krumhansl-Kessler probe-tone profiles.
    KrumhanslKessler,
}

/// Key detection (pure DSP; see ADR 0004).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct KeyConfig {
    /// Key templates.
    pub profile: KeyProfile,
    /// Harmonic-percussive separation: median filter length across time, in frames (odd).
    pub hpss_time_kernel_frames: u32,
    /// Harmonic-percussive separation: median filter length across frequency, in bins (odd).
    pub hpss_freq_kernel_bins: u32,
    /// Lowest frequency folded into the chroma, in Hz.
    pub chroma_min_hz: f32,
    /// Highest frequency folded into the chroma, in Hz.
    pub chroma_max_hz: f32,
    /// Estimate the track's tuning offset from A440 before building chroma.
    pub estimate_tuning: bool,
    /// Harmonic energy share below which the track counts as percussive: no key is reported.
    pub min_harmonic_ratio: f32,
    /// Bars per voting stretch: each stretch votes for the key its chroma fits best.
    pub window_bars: u32,
    /// Seconds per voting stretch when the track has no beat grid.
    pub window_s: f32,
}

impl Default for KeyConfig {
    fn default() -> Self {
        Self {
            profile: KeyProfile::KrumhanslKessler,
            hpss_time_kernel_frames: 17,
            hpss_freq_kernel_bins: 17,
            chroma_min_hz: 55.0,
            chroma_max_hz: 2_000.0,
            estimate_tuning: true,
            min_harmonic_ratio: 0.2,
            window_bars: 8,
            window_s: 15.0,
        }
    }
}

/// Section and phrase boundaries.
///
/// Boundaries always sit on downbeats. Section lengths that are multiples of 8 or 4 bars,
/// counted from the previous boundary, are preferred through a prior; they are not required
/// (4-bar sections, 2-bar tags and pickups exist).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StructureConfig {
    /// Nominal phrase length in bars. Phrase starts inside a long section are counted in steps
    /// of this from the section start.
    pub phrase_bars: u32,
    /// Prior weight for a boundary a multiple of 8 bars after the previous one.
    pub prior_multiple_of_8: f32,
    /// Prior weight for a boundary a multiple of 4 (but not 8) bars after the previous one.
    pub prior_multiple_of_4: f32,
    /// Prior weight for any other bar count.
    pub prior_other: f32,
    /// Half-width of the checkerboard novelty kernel, in bars.
    pub novelty_kernel_bars: u32,
    /// Normalized novelty (after the prior) a downbeat needs to become a boundary.
    pub boundary_threshold: f32,
    /// Novelty is divided by the larger of the track's strongest novelty and this floor, so
    /// the small fluctuations of a homogeneous track are not stretched into sections.
    pub novelty_floor: f32,
    /// Shortest section, in bars.
    pub min_section_bars: u32,
    /// Two sections are the same material (their bars join one repetition group, AN-01) when
    /// their bars, compared in step from each section's start, are at least this similar on
    /// average (the self-similarity of instrumentation and rhythm, 0..1).
    pub repeat_min_similarity: f32,
}

impl Default for StructureConfig {
    fn default() -> Self {
        Self {
            phrase_bars: 8,
            prior_multiple_of_8: 1.0,
            prior_multiple_of_4: 0.7,
            prior_other: 0.35,
            novelty_kernel_bars: 4,
            boundary_threshold: 0.3,
            novelty_floor: 0.2,
            min_section_bars: 2,
            repeat_min_similarity: 0.5,
        }
    }
}

/// Per-section descriptors.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DescriptorConfig {
    /// Upper edge of the band that counts as bass and kick, in Hz.
    pub low_band_max_hz: f32,
    /// A section has bass when its low-band level is within this many dB of the track's
    /// loudest section's low-band level.
    pub has_bass_rel_db: f32,
    /// A section has a beat when its onset envelope's autocorrelation at the beat period
    /// reaches this value (0..1).
    pub has_beat_min_periodicity: f32,
    /// With stems: a section whose vocal stem carries at most this share of the energy has no
    /// vocal activity (0).
    pub vocal_share_silent: f32,
    /// With stems: a section whose vocal stem carries at least this share has full vocal
    /// activity (1); linear in between.
    pub vocal_share_full: f32,
}

impl Default for DescriptorConfig {
    fn default() -> Self {
        Self {
            low_band_max_hz: 150.0,
            has_bass_rel_db: -12.0,
            has_beat_min_periodicity: 0.3,
            vocal_share_silent: 0.02,
            vocal_share_full: 0.2,
        }
    }
}

/// The mix map (TR-08): what the planner reads to choose where and how to mix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MixMapConfig {
    /// Bars between candidate mix points inside a section (pop and hip-hop phrases are often
    /// four bars).
    pub point_every_bars: u32,
    /// A recorded fade-out lasts at least this long, in seconds.
    pub fade_min_s: f64,
    /// A fade-out takes the music close to silence: from the level held before it to the last
    /// second before the audible end it falls at least this far, in dB (a cold ending's last
    /// hit and its reverb fall less before the file ends).
    pub fade_min_drop_db: f32,
    /// A fade-out falls at least this fast on average, in dB per second.
    pub fade_min_slope_db_per_s: f32,
    /// A fade-out is a ramp: a straight line in dB explains at least this share of the
    /// level's variance over it (a step down to a quiet outro does not).
    pub fade_min_fit: f32,
    /// A last section this far below body level, without a fade, is a quiet outro, in LU.
    pub quiet_outro_lu: f32,
    /// Drums play where at least this share of the grid's beats land on a strong attack and
    /// the low band sounds (`drums_max_low_below_body_db`): rhythmic syllables or hats over
    /// chords land on the beats too, without a kick (AN-01).
    pub drums_min_strong_share: f32,
    /// Drums also play, whatever the grid says, where attacks pulse and the low band sounds
    /// (below). A grid on the wrong tempo or half a beat off (the DSP tracker on swing) puts
    /// its beats between the attacks; the pulse does not depend on the grid. At some beat
    /// period (0.25 to 1.2 s) the normalized autocorrelation of the attack strength stands at
    /// least this far above its lowest value from half that period on: drums repeat; pads,
    /// voices and risers do not (fixtures: drums 0.54 and up, pads 0.13 and below).
    pub drums_min_pulse: f32,
    /// ...and, for either test, the low band (below 150 Hz) is no more than this far below its
    /// level in the body of the track, in dB: kicks fill it, hats alone (a hats-and-chords
    /// intro) or a sung line over chords do not (fixtures: drums -12 dB and up, passages
    /// without drums or bass -39 dB and below).
    pub drums_max_low_below_body_db: f32,
    /// Something pitched plays (bass, chords, voice) where the harmonic share of the energy is
    /// at least this (drums alone are mostly percussive).
    pub pitched_min_harmonic_share: f32,
    /// Crossover between the low and mid bands of the per-beat band levels, in Hz. Must equal
    /// `engine.eq.low_mid_hz`, so the planner can predict an EQ move exactly as the engine
    /// applies it.
    pub band_low_mid_hz: f64,
    /// Crossover between the mid and high bands, in Hz. Must equal `engine.eq.mid_high_hz`.
    pub band_mid_high_hz: f64,
}

impl Default for MixMapConfig {
    fn default() -> Self {
        Self {
            point_every_bars: 4,
            fade_min_s: 4.0,
            fade_min_drop_db: 20.0,
            fade_min_slope_db_per_s: 0.5,
            fade_min_fit: 0.75,
            quiet_outro_lu: 6.0,
            drums_min_strong_share: 0.6,
            drums_min_pulse: 0.3,
            drums_max_low_below_body_db: 25.0,
            pitched_min_harmonic_share: 0.35,
            band_low_mid_hz: 250.0,
            band_mid_high_hz: 4_000.0,
        }
    }
}

/// Musical events, section labels and the hook (AN-02, AN-04, ADR 0032). Found from signal
/// features of the beat analysis (the percussive split, the low band, attack density and
/// brightness), no model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EventsConfig {
    /// A breakdown is at least this many bars without drums or without the low band, inside
    /// the body (between the first and the last bar with drums).
    pub breakdown_min_bars: u32,
    /// The low band (below 150 Hz, kicks count) is absent where a bar's level there is at
    /// least this far below the body's, dB (fixtures: kick or bass at most 6 dB below, neither
    /// 26 dB and more).
    pub low_absent_db: f32,
    /// The bass is absent where a bar's low-band floor (the quietest fifth of its 10 ms
    /// frames: what sounds between the kicks) is at least this far below the body's (the
    /// fullest tenth of bars), dB. The kick's tail fills the floor too: on the fixtures a
    /// kick alone sits 5.3 dB under a kick with a bassline, no bass at all 60 dB under.
    pub bass_absent_db: f32,
    /// At a drop the bass comes back to within this of its body level, dB, over the two bars
    /// after it (fixtures: 0.0 to 0.8 dB).
    pub drop_bass_within_db: f32,
    /// ...having risen at least this much from the two bars before, dB (fixtures: 5.3 after
    /// a build of drums without the bass, 60 after a breakdown).
    pub drop_min_rise_db: f32,
    /// A build of drums without the bass is at least this many bars.
    pub build_min_bars: u32,
    /// A rising build (the last bars of a breakdown getting denser or brighter) is at least
    /// this many bars: over fewer, a vocal line's four-bar pattern rises too.
    pub rising_build_min_bars: u32,
    /// A rising build: attack density or brightness rises along a line over its bars that
    /// explains at least this share of their variance.
    pub build_min_fit: f32,
    /// ...and rises at least this much over the build, as a share of its starting value.
    pub build_min_rise: f32,
    /// Without vocal activity, every section counts as this much sung in the hook score
    /// (AN-04): repetition and level decide.
    pub hook_unknown_vocal: f32,
    /// The strongest part of the hook (the part a tease plays) is this many bars, or the
    /// whole occurrence when it is shorter (at least four bars where it can be).
    pub hook_strongest_bars: u32,
}

impl Default for EventsConfig {
    fn default() -> Self {
        Self {
            breakdown_min_bars: 4,
            low_absent_db: 15.0,
            bass_absent_db: 3.0,
            drop_bass_within_db: 2.0,
            drop_min_rise_db: 3.0,
            build_min_bars: 2,
            rising_build_min_bars: 4,
            build_min_fit: 0.8,
            build_min_rise: 0.5,
            hook_unknown_vocal: 0.5,
            hook_strongest_bars: 8,
        }
    }
}

/// Cue candidates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct CueConfig {
    /// Mix-in candidates are phrase starts within this leading fraction of the track.
    pub mix_in_region_fraction: f32,
    /// Mix-out candidates are phrase starts within this trailing fraction of the track.
    pub mix_out_region_fraction: f32,
    /// At most this many mix-in and this many mix-out candidates are kept.
    pub max_candidates_each: u32,
}

impl Default for CueConfig {
    fn default() -> Self {
        Self {
            mix_in_region_fraction: 0.4,
            mix_out_region_fraction: 0.4,
            max_candidates_each: 4,
        }
    }
}

/// Stem separation (ADR 0024). A separator runs only in a build that has one; the research-only
/// ones exist only in the personal build (`--features research-models`) and run only when
/// [`StemsConfig::allow_research_models`] is also on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StemsConfig {
    /// Allow separators whose weights are research-only (trained on data whose terms forbid
    /// commercial use, such as `htdemucs`). Off by default. It has an effect only in a build
    /// made with the `research-models` feature, which is never distributed; a sellable build
    /// does not contain those models at all.
    pub allow_research_models: bool,
    /// Threads a separator's inference runs on. Fixed, so two runs give the same stems
    /// (the runtime's arithmetic may depend on how work is split; htdemucs' stored stems were
    /// measured identical at 4, 6 and 8). Six, the development Mac's performance cores: a
    /// 4-minute song took 53 s at 6, 58 to 72 s at 4 and 37 s at 8 (load 12 to 16, ST-02).
    pub threads: u32,
    /// Which separator the live process runs in the background (ST-04): `htdemucs`
    /// (research-only: personal build, with [`StemsConfig::allow_research_models`]), `folder`
    /// (stems another program made, read from [`StemsConfig::folder`]), `licensed` (the seat
    /// for a vendor's on-device splitter, empty until one is signed for: ST-06), or `none`. A
    /// separator this build or this setting does not allow means no stems; a set never waits
    /// for them.
    pub separator: String,
    /// For the `folder` separator: a directory holding, for each audio file, a directory named
    /// after the file without its extension with `vocals.wav`, `drums.wav` and `bass.wav` at
    /// the file's rate and length (`other` is derived, as for every separator).
    pub folder: Option<String>,
    /// How activity is read from stems (AN-03).
    pub activity: ActivityConfig,
    /// Use Apple's Music Understanding framework (macOS 27 and later, in a build with the
    /// `system-analysis` feature) as the activity source of tracks without stems (ST-06): the
    /// analysis worker asks it once per track and stores the answer, and a set reads vocals,
    /// drums, bass and other per beat from it. It gives no audio. On by default; where the
    /// framework is absent nothing changes.
    pub system_activity: bool,
}

/// How a stem's activity per beat is read from its level (AN-03), and vocal lines from the
/// vocal activity. Not analysis parameters of the beat analysis: like all of
/// [`StemsConfig`], outside the fingerprint (ADR 0024).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ActivityConfig {
    /// A beat whose stem level is at most this many dB under the stem's body level is fully
    /// active (1).
    pub full_below_body_db: f32,
    /// A beat this many dB or more under the stem's body level is silent (0); linear between.
    pub silent_below_body_db: f32,
    /// A beat quieter than this (LUFS), or a stem whose body is, is silent whatever its body.
    pub floor_lufs: f32,
    /// A beat whose vocal activity reaches this is inside a vocal line.
    pub line_on: f32,
    /// A vocal line is at least this many beats long; shorter runs are bleed or ad-libs.
    pub line_min_beats: u32,
    /// A mix point "follows a line" when one ended at most this many beats before it.
    pub just_ended_beats: u32,
    /// A mix point says when the next line starts if it starts within this many beats.
    pub starts_within_beats: u32,
    /// A section has a beat when its mean drums activity reaches this (sources that know the
    /// drums only).
    pub section_beat_on: f32,
}

impl Default for ActivityConfig {
    fn default() -> Self {
        Self {
            full_below_body_db: 6.0,
            silent_below_body_db: 24.0,
            floor_lufs: -50.0,
            line_on: 0.5,
            line_min_beats: 2,
            just_ended_beats: 4,
            starts_within_beats: 16,
            section_beat_on: 0.5,
        }
    }
}

impl Default for StemsConfig {
    fn default() -> Self {
        Self {
            allow_research_models: false,
            threads: 6,
            separator: "htdemucs".to_owned(),
            folder: None,
            activity: ActivityConfig::default(),
            system_activity: true,
        }
    }
}
