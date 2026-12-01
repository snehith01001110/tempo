//! Set-planning parameters. Not part of the analysis cache key.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ConfigError;
use super::check::{ensure, in_range};

/// Parameters for selection, transition planning, operator requests and skip.
///
/// The planner (M3) extends this section; the values here are the rules the brief states.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PlannerConfig {
    /// Beatmatching limits.
    pub tempo: TempoMatchConfig,
    /// Harmonic-mixing costs.
    pub key: KeyMatchConfig,
    /// Energy-arc rules.
    pub energy: EnergyConfig,
    /// Transition lengths and timing.
    pub transitions: TransitionConfig,
    /// When analysis is trusted enough for beat-synced transitions.
    pub confidence: ConfidenceConfig,
    /// Look-ahead sequencing.
    pub sequencing: SequencingConfig,
    /// `play_next`, `play_soon` and `skip`.
    pub requests: RequestConfig,
}

impl PlannerConfig {
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        let t = &self.tempo;
        in_range(t.sync_freely_max, 0.0, 0.5, "planner.tempo.sync_freely_max")?;
        in_range(
            t.sync_with_ramp_max,
            0.0,
            0.5,
            "planner.tempo.sync_with_ramp_max",
        )?;
        ensure(
            t.sync_freely_max <= t.sync_with_ramp_max,
            "planner.tempo.sync_freely_max",
            "must not exceed sync_with_ramp_max",
        )?;
        in_range(
            t.ramp_max_change_per_bar,
            0.0001,
            0.05,
            "planner.tempo.ramp_max_change_per_bar",
        )?;
        let k = &self.key;
        ensure(
            k.max_pitch_shift_semitones <= 2,
            "planner.key.max_pitch_shift_semitones",
            "must be at most 2",
        )?;
        for (value, field) in [
            (k.cost_same, "planner.key.cost_same"),
            (k.cost_adjacent, "planner.key.cost_adjacent"),
            (k.cost_relative, "planner.key.cost_relative"),
            (k.cost_clash, "planner.key.cost_clash"),
            (k.pitch_shift_penalty, "planner.key.pitch_shift_penalty"),
        ] {
            in_range(value, 0.0, 1.0, field)?;
        }
        in_range(
            self.energy.max_drop_without_arc,
            0.0,
            1.0,
            "planner.energy.max_drop_without_arc",
        )?;
        let tr = &self.transitions;
        ensure(
            !tr.blend_lengths_beats.is_empty() && tr.blend_lengths_beats.iter().all(|&b| b > 0),
            "planner.transitions.blend_lengths_beats",
            "must list at least one positive length",
        )?;
        ensure(
            tr.quick_blend_min_beats > 0 && tr.quick_blend_min_beats <= tr.quick_blend_max_beats,
            "planner.transitions.quick_blend_min_beats",
            "must be positive and at most quick_blend_max_beats",
        )?;
        in_range(
            tr.bass_swap_beats,
            0.0,
            8.0,
            "planner.transitions.bass_swap_beats",
        )?;
        ensure(
            tr.cut_crossfade_min_ms > 0.0 && tr.cut_crossfade_min_ms <= tr.cut_crossfade_max_ms,
            "planner.transitions.cut_crossfade_min_ms",
            "must be positive and at most cut_crossfade_max_ms",
        )?;
        in_range(
            f64::from(self.confidence.min_grid_stability_for_sync),
            0.0,
            1.0,
            "planner.confidence.min_grid_stability_for_sync",
        )?;
        in_range(
            f64::from(self.confidence.min_meter_confidence_for_sync),
            0.0,
            1.0,
            "planner.confidence.min_meter_confidence_for_sync",
        )?;
        let s = &self.sequencing;
        ensure(
            s.beam_width >= 1 && s.lookahead_tracks >= 1,
            "planner.sequencing.beam_width",
            "beam_width and lookahead_tracks must be at least 1",
        )?;
        let r = &self.requests;
        ensure(
            r.skip_compress_min_beats > 0 && r.skip_compress_min_beats <= r.skip_compress_max_beats,
            "planner.requests.skip_compress_min_beats",
            "must be positive and at most skip_compress_max_beats",
        )?;
        ensure(
            r.play_soon_default_within >= 1,
            "planner.requests.play_soon_default_within",
            "must be at least 1",
        )?;
        in_range(
            r.play_soon_bridge_margin,
            0.0,
            1.0,
            "planner.requests.play_soon_bridge_margin",
        )?;
        Ok(())
    }
}

/// Beatmatching limits. Tempo gaps are relative (`|a − b| / a`) after choosing the best of 1×,
/// 2× and ½×.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TempoMatchConfig {
    /// Gaps up to this are beat-synced freely (about 86% of real DJ adjustments are under 5%).
    pub sync_freely_max: f64,
    /// Gaps up to this are beat-synced with a gradual tempo ramp; larger gaps are never
    /// beatmatched and use an unsynced template.
    pub sync_with_ramp_max: f64,
    /// Fastest tempo ramp, as a fraction of tempo per bar.
    pub ramp_max_change_per_bar: f64,
    /// Consider half-time and double-time equivalence (85 ↔ 170 BPM) before the gap test.
    pub consider_half_double: bool,
}

impl Default for TempoMatchConfig {
    fn default() -> Self {
        Self {
            sync_freely_max: 0.05,
            sync_with_ramp_max: 0.10,
            ramp_max_change_per_bar: 0.005,
            consider_half_double: true,
        }
    }
}

/// Harmonic-mixing costs, each in 0..1, scaled by key confidence and by how much tonal content
/// overlaps in the chosen transition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct KeyMatchConfig {
    /// Same Camelot code.
    pub cost_same: f64,
    /// ±1 on the Camelot wheel, same letter.
    pub cost_adjacent: f64,
    /// Same number, other letter (relative major/minor).
    pub cost_relative: f64,
    /// Any other pair.
    pub cost_clash: f64,
    /// Largest pitch shift used to fix a key clash, in semitones.
    pub max_pitch_shift_semitones: u8,
    /// Extra cost of using a pitch shift at all (rare in real DJ practice).
    pub pitch_shift_penalty: f64,
}

impl Default for KeyMatchConfig {
    fn default() -> Self {
        Self {
            cost_same: 0.0,
            cost_adjacent: 0.15,
            cost_relative: 0.2,
            cost_clash: 1.0,
            max_pitch_shift_semitones: 1,
            pitch_shift_penalty: 0.3,
        }
    }
}

/// Energy-arc rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EnergyConfig {
    /// Largest energy drop (0..1 scale) between consecutive tracks that the arc does not ask for.
    pub max_drop_without_arc: f64,
}

impl Default for EnergyConfig {
    fn default() -> Self {
        Self {
            max_drop_without_arc: 0.2,
        }
    }
}

/// Transition lengths and timing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TransitionConfig {
    /// Overlap lengths a `BlendBassSwap` may use, in beats (real mixes cluster at multiples of 32).
    pub blend_lengths_beats: Vec<u32>,
    /// Shortest `QuickBlend` overlap, in beats.
    pub quick_blend_min_beats: u32,
    /// Longest `QuickBlend` overlap, in beats.
    pub quick_blend_max_beats: u32,
    /// Duration of the low-band swap at a phrase boundary, in beats.
    pub bass_swap_beats: f64,
    /// Shortest crossfade used by `CutOnOne`, in milliseconds.
    pub cut_crossfade_min_ms: f64,
    /// Longest crossfade used by `CutOnOne`, in milliseconds.
    pub cut_crossfade_max_ms: f64,
}

impl Default for TransitionConfig {
    fn default() -> Self {
        Self {
            blend_lengths_beats: vec![16, 32, 64],
            quick_blend_min_beats: 8,
            quick_blend_max_beats: 16,
            bass_swap_beats: 1.0,
            cut_crossfade_min_ms: 5.0,
            cut_crossfade_max_ms: 10.0,
        }
    }
}

/// When analysis is trusted enough for beat-synced transitions. Below either threshold a track
/// is still playable but only with unsynced templates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ConfidenceConfig {
    /// Minimum `grid_stability` for beat-synced templates.
    pub min_grid_stability_for_sync: f32,
    /// Minimum `meter_confidence` for beat-synced templates.
    pub min_meter_confidence_for_sync: f32,
}

impl Default for ConfidenceConfig {
    fn default() -> Self {
        Self {
            min_grid_stability_for_sync: 0.7,
            min_meter_confidence_for_sync: 0.6,
        }
    }
}

/// Look-ahead sequencing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SequencingConfig {
    /// Beam width of the look-ahead search.
    pub beam_width: u32,
    /// How many tracks ahead the search plans.
    pub lookahead_tracks: u32,
    /// Minimum number of other tracks between two tracks by the same artist.
    pub artist_separation_tracks: u32,
}

impl Default for SequencingConfig {
    fn default() -> Self {
        Self {
            beam_width: 8,
            lookahead_tracks: 3,
            artist_separation_tracks: 3,
        }
    }
}

/// Operator requests.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RequestConfig {
    /// When `play_next` arrives during a transition, the incoming track plays at least this many
    /// beats before the requested track mixes in.
    pub play_next_min_dwell_beats: u32,
    /// Default `within_tracks` for `play_soon`.
    pub play_soon_default_within: u32,
    /// A bridged route is used only if its cost beats the direct transition by this fraction.
    pub play_soon_bridge_margin: f64,
    /// `skip` waits for the next phrase boundary only if it is at most this many beats away.
    pub skip_max_wait_beats: u32,
    /// A running transition compressed by `skip` finishes in at least this many beats.
    pub skip_compress_min_beats: u32,
    /// A running transition compressed by `skip` finishes in at most this many beats.
    pub skip_compress_max_beats: u32,
}

impl Default for RequestConfig {
    fn default() -> Self {
        Self {
            play_next_min_dwell_beats: 32,
            play_soon_default_within: 3,
            play_soon_bridge_margin: 0.15,
            skip_max_wait_beats: 16,
            skip_compress_min_beats: 4,
            skip_compress_max_beats: 8,
        }
    }
}
