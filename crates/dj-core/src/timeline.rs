//! The `Timeline`: the only thing the engine executes.
//!
//! The planner compiles musical decisions into a timeline expressed in **output sample time**.
//! The engine knows no music theory: it plays each [`Clip`] by following its [`WarpMap`] and
//! applies its [`AutomationLane`]s sample-accurately. The same timeline renders offline and live.
//!
//! # Units
//!
//! - Output time is a `u64` sample index at [`Timeline::sample_rate_hz`], counted from the
//!   start of the session.
//! - Source position is an `f64` frame index into the clip's track as loaded by the engine:
//!   decoded (with gapless trimming) and resampled to the output rate. Frame 0 is the first
//!   decoded frame, the same origin analysis uses (`frame = seconds × sample_rate_hz`).
//!
//! # JSON
//!
//! Timelines serialize to JSON with [`Timeline::to_json`]. The format is versioned by
//! [`TIMELINE_SCHEMA_VERSION`]; `schemas/timeline.schema.json` is generated from these types.
//! Parsing is exact: a timeline survives a JSON round trip bit for bit.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::TrackId;
use crate::stems::Stem;

/// Version of the timeline JSON format.
pub const TIMELINE_SCHEMA_VERSION: u32 = 1;

/// A warp segment within this of ratio 1 plays at the track's own tempo: the engine reads it
/// directly, without its stretcher (the engine's own bound).
pub const NATIVE_RATIO_TOLERANCE: f64 = 1e-7;

/// A pitch lane within this of 0 semitones does not engage the stretcher (the engine's own
/// bound).
pub const NATIVE_PITCH_TOLERANCE: f32 = 1e-4;

/// A complete instruction for the engine from `start_sample` on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    /// Must equal [`TIMELINE_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Output sample rate this timeline's sample positions refer to.
    pub sample_rate_hz: u32,
    /// Monotonically increasing revision; the engine reports which revision it is playing.
    pub revision: u64,
    /// The engine switches to this timeline at the first block boundary at or after this output
    /// sample. Clips may begin earlier (a clip that is already playing continues).
    pub start_sample: u64,
    /// What each deck plays, and how.
    pub clips: Vec<Clip>,
    /// Master-bus automation.
    #[serde(default)]
    pub master: MasterLanes,
}

/// One track on one deck slot.
///
/// A clip owns its deck from its first warp anchor until the next clip on the same deck starts
/// (or forever if none does). Its lanes apply during that interval, which may extend past the
/// last warp anchor so effect tails (echo) can be automated after the dry signal ends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    /// Deck slot, `0..decks`.
    pub deck: u8,
    /// Which audio to play.
    pub media: MediaRef,
    /// Constant gain applied before the fader (loudness normalization), in dB.
    pub trim_db: f32,
    /// Output-time to source-frame mapping.
    pub warp: WarpMap,
    /// Per-deck automation.
    #[serde(default)]
    pub lanes: DeckLanes,
    /// The stems this clip plays (ADR 0025, EN-02); absent: the whole track, as before. A
    /// clip of only the vocals on one deck and one of the rest on another lets each have its
    /// own effects and timing: an acapella echoed out while its instrumental plays dry, a hook
    /// teased without its vocal. Its stem lanes still apply to the stems it names. The deck
    /// reads the track's stems over the whole clip; where they are not loaded (given up, or
    /// never stored) it plays the mix if the clip names the drums and nothing otherwise, so a
    /// split song never doubles and its beat stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<Stem>>,
}

impl Clip {
    /// Whether the clip plays `stem` (every stem when it names none).
    pub fn plays(&self, stem: Stem) -> bool {
        self.sources.as_ref().is_none_or(|s| s.contains(&stem))
    }

    /// Whether the clip names its stems and leaves some out: it needs the track's stems
    /// wherever it plays.
    pub fn is_split(&self) -> bool {
        self.sources
            .as_ref()
            .is_some_and(|s| Stem::ALL.iter().any(|x| !s.contains(x)))
    }

    /// Whether the clip plays its track at its own tempo and pitch: every warp segment at
    /// ratio 1 (within [`NATIVE_RATIO_TOLERANCE`]) and no pitch lane away from 0, so the deck
    /// never engages its stretcher (ADR 0013).
    pub fn is_native(&self) -> bool {
        let segments_native = self.warp.anchors.windows(2).all(|w| {
            let out = w[1].output_sample.saturating_sub(w[0].output_sample) as f64;
            out > 0.0
                && ((w[1].source_frame - w[0].leaves_from()) / out - 1.0).abs()
                    <= NATIVE_RATIO_TOLERANCE
        });
        let pitch_flat = self.lanes.pitch_semitones.as_ref().is_none_or(|l| {
            l.points
                .iter()
                .all(|p| p.value.abs() <= NATIVE_PITCH_TOLERANCE)
        });
        segments_native && pitch_flat
    }

    /// The lowest and highest source frame its warp map plays (anchors, and where jumps land),
    /// or `None` without anchors.
    pub fn source_range(&self) -> Option<(f64, f64)> {
        let mut range: Option<(f64, f64)> = None;
        for a in &self.warp.anchors {
            for x in [a.source_frame, a.leaves_from()] {
                range = Some(range.map_or((x, x), |(lo, hi)| (lo.min(x), hi.max(x))));
            }
        }
        range
    }
}

/// Reference to the audio a clip plays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaRef {
    /// Content hash of the file.
    pub track_id: TrackId,
    /// File path, for offline rendering without a library. Live playback resolves the track
    /// through the library and ignores this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Mapping from output samples to source frames, monotone between jumps.
///
/// Between consecutive anchors the source position is interpolated linearly; the slope is the
/// playback ratio (1.0 = native speed). During beat-synced passages the planner places one
/// anchor per beat, which also locks variable-tempo tracks to the master grid. The deck plays
/// from the first anchor to the last and is silent outside that span.
///
/// An anchor may be a **jump** ([`WarpAnchor::jump_to`], ADR 0025): the segment arriving at it
/// ends at its `source_frame`, the segment leaving it starts at `jump_to`. A loop is a jump
/// back; a roll is a run of shorter and shorter loops. Output time always increases; the
/// engine plays a jump as one continuous signal (a short crossfade from the old position to
/// the new), so the time-stretcher, filters and echo never restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarpMap {
    /// At least two anchors, strictly increasing in output sample; within each segment the
    /// source frame strictly increases too (from the first anchor's `jump_to`, if it has one).
    pub anchors: Vec<WarpAnchor>,
}

/// A point of a [`WarpMap`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarpAnchor {
    /// Output sample.
    pub output_sample: u64,
    /// Source frame playing at that output sample (at a jump: the frame the segment arriving
    /// here ends on).
    pub source_frame: f64,
    /// A jump: playback continues from this source frame after this anchor. Absent on
    /// ordinary anchors, and never on a map's first or last anchor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump_to: Option<f64>,
}

impl WarpAnchor {
    /// An ordinary anchor (not a jump).
    pub const fn new(output_sample: u64, source_frame: f64) -> Self {
        Self {
            output_sample,
            source_frame,
            jump_to: None,
        }
    }

    /// A jump: the segment arriving here ends at `from`; playback continues from `to`.
    pub const fn jump(output_sample: u64, from: f64, to: f64) -> Self {
        Self {
            output_sample,
            source_frame: from,
            jump_to: Some(to),
        }
    }

    /// The source frame the segment after this anchor starts from.
    pub fn leaves_from(&self) -> f64 {
        self.jump_to.unwrap_or(self.source_frame)
    }

    /// Whether this anchor is a jump.
    pub const fn is_jump(&self) -> bool {
        self.jump_to.is_some()
    }
}

impl WarpMap {
    /// The jump anchors, in output order.
    pub fn jumps(&self) -> impl Iterator<Item = &WarpAnchor> {
        self.anchors.iter().filter(|a| a.is_jump())
    }

    /// Output span `[first, last]` the deck plays, if the map has anchors.
    pub fn span(&self) -> Option<(u64, u64)> {
        Some((
            self.anchors.first()?.output_sample,
            self.anchors.last()?.output_sample,
        ))
    }

    /// The anchors `(a, b)` whose segment contains output sample `t`.
    fn segment_at(&self, t: u64) -> Option<(&WarpAnchor, &WarpAnchor)> {
        let (first, last) = self.span()?;
        if t < first || t > last {
            return None;
        }
        // Index of the first anchor strictly after t (at least 1 because t >= first).
        let after = self
            .anchors
            .partition_point(|a| a.output_sample <= t)
            .min(self.anchors.len() - 1)
            .max(1);
        Some((&self.anchors[after - 1], &self.anchors[after]))
    }

    /// Source frame at output sample `t`, or `None` outside the playing span. At a jump
    /// anchor's own output sample this is the frame jumped to.
    pub fn source_at(&self, t: u64) -> Option<f64> {
        let (a, b) = self.segment_at(t)?;
        let span = (b.output_sample - a.output_sample) as f64;
        let x = (t - a.output_sample) as f64 / span;
        let from = a.leaves_from();
        Some(from + (b.source_frame - from) * x)
    }

    /// Playback ratio at output sample `t`, or `None` outside the playing span.
    pub fn ratio_at(&self, t: u64) -> Option<f64> {
        let (a, b) = self.segment_at(t)?;
        Some((b.source_frame - a.leaves_from()) / (b.output_sample - a.output_sample) as f64)
    }

    /// Source frames played from the first anchor up to output sample `t`, counted
    /// continuously through jumps, plus the first anchor's source frame: equal to
    /// [`WarpMap::source_at`] while no jump has been passed. `None` outside the playing span.
    /// Linear in the number of anchors; the engine precomputes what it needs instead.
    pub fn played_at(&self, t: u64) -> Option<f64> {
        let source = self.source_at(t)?;
        let offset: f64 = self
            .anchors
            .iter()
            .filter(|a| a.output_sample <= t)
            .filter_map(|a| a.jump_to.map(|to| a.source_frame - to))
            .sum();
        Some(source + offset)
    }
}

/// Shape of an automation segment from one point to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CurveShape {
    /// Straight line.
    Linear,
    /// Equal-power: rising segments follow a quarter sine, falling segments a quarter cosine,
    /// so a fade-out and a fade-in of equal length sum to constant power.
    EqualPower,
    /// Geometric interpolation (constant ratio per sample), for frequencies and gains. Both
    /// endpoint values must be positive.
    Exponential,
    /// Keep this point's value until the next point, then jump. The engine slew-limits the
    /// jump so it cannot click.
    Hold,
}

impl CurveShape {
    /// Value at fraction `x` (0..=1) of the way from `v0` to `v1`.
    pub fn interpolate(self, v0: f32, v1: f32, x: f64) -> f32 {
        let x = x.clamp(0.0, 1.0);
        let (v0, v1) = (f64::from(v0), f64::from(v1));
        let v = match self {
            CurveShape::Linear => v0 + (v1 - v0) * x,
            CurveShape::EqualPower => {
                let quarter = std::f64::consts::FRAC_PI_2 * x;
                if v1 >= v0 {
                    v0 + (v1 - v0) * quarter.sin()
                } else {
                    v1 + (v0 - v1) * quarter.cos()
                }
            }
            CurveShape::Exponential => {
                if v0 > 0.0 && v1 > 0.0 {
                    v0 * (v1 / v0).powf(x)
                } else {
                    // Invalid for exponential; validation rejects it. Degrade to linear.
                    v0 + (v1 - v0) * x
                }
            }
            CurveShape::Hold => {
                if x < 1.0 {
                    v0
                } else {
                    v1
                }
            }
        };
        v as f32
    }
}

/// A breakpoint of an [`AutomationLane`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LanePoint {
    /// Output sample.
    pub at: u64,
    /// Parameter value at `at` (units depend on the lane).
    pub value: f32,
    /// Shape of the segment from this point to the next. Ignored on the last point.
    pub shape: CurveShape,
}

/// A piecewise automation curve. Before the first point the first value holds; after the last
/// point the last value holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutomationLane {
    /// At least one point, strictly increasing in `at`.
    pub points: Vec<LanePoint>,
}

impl AutomationLane {
    /// A lane holding one value forever.
    pub fn constant(value: f32) -> Self {
        Self {
            points: vec![LanePoint {
                at: 0,
                value,
                shape: CurveShape::Hold,
            }],
        }
    }

    /// Value at output sample `t`, or `None` if the lane has no points.
    pub fn value_at(&self, t: u64) -> Option<f32> {
        let first = self.points.first()?;
        let last = self.points.last()?;
        if t <= first.at {
            return Some(first.value);
        }
        if t >= last.at {
            return Some(last.value);
        }
        let after = self.points.partition_point(|p| p.at <= t);
        let (a, b) = (&self.points[after - 1], &self.points[after]);
        let x = (t - a.at) as f64 / (b.at - a.at) as f64;
        Some(a.shape.interpolate(a.value, b.value, x))
    }
}

/// Per-deck automation. An absent lane means the parameter's neutral value
/// ([`LaneParam::neutral`]); absent filter lanes mean the filter is bypassed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeckLanes {
    /// Fader gain, linear amplitude (1.0 = unity).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain: Option<AutomationLane>,
    /// Isolator low band, linear gain (0.0 = kill, 1.0 = unity).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq_low: Option<AutomationLane>,
    /// Isolator mid band, linear gain (0.0 = kill, 1.0 = unity).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq_mid: Option<AutomationLane>,
    /// Isolator high band, linear gain (0.0 = kill, 1.0 = unity).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq_high: Option<AutomationLane>,
    /// High-pass cutoff in Hz. Absent: bypassed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hpf_hz: Option<AutomationLane>,
    /// Low-pass cutoff in Hz. Absent: bypassed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lpf_hz: Option<AutomationLane>,
    /// Filter resonance as Q (0.707 = no peak).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter_q: Option<AutomationLane>,
    /// Echo send level, 0..1. Post-fader.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_send: Option<AutomationLane>,
    /// Echo feedback, 0..0.99.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_feedback: Option<AutomationLane>,
    /// Echo delay in output samples (the planner converts beat divisions using the tempo).
    /// Required whenever `echo_send` is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_delay_samples: Option<AutomationLane>,
    /// Pitch shift in semitones, independent of playback ratio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_semitones: Option<AutomationLane>,
    /// Echo hold, 0 (off) to 1 (held; ADR 0025). Held, the echo's input closes and what is in
    /// its line repeats at unity, unfiltered, pass after pass; a limiter inside the loop keeps
    /// it from growing. A DJ freezes the last beat or bar of the outgoing song this way and
    /// lets it spin while the next song drops. Requires `echo_delay_samples`; keep the delay
    /// constant while held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_hold: Option<AutomationLane>,
    /// Echo return level, 0..1 (1 when absent). The echo's output is added after the fader, so
    /// this is what silences it: the end of a held loop on the downbeat of a drop, or an
    /// echo tail cut short. Requires `echo_delay_samples`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_return: Option<AutomationLane>,
    /// Reverb send level, 0..1 (ADR 0025): the deck's output after the fader and its echo goes
    /// to the one reverb on the master bus at this level. A DJ washes the outgoing song into
    /// the reverb (send up, fader down on the one) so it dissolves into a tail of the set
    /// decay under the next song's entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverb_send: Option<AutomationLane>,
    /// Varispeed (ADR 0025): from this lane's first point to the end of the clip, the deck
    /// stops following the warp map and reads the source at this rate (source frames per
    /// output sample; 1 is native speed, 0 stopped, negative backwards), with pitch following
    /// the rate as on a turntable. A brake falls to 0 over a beat or two; a spin-back pulls
    /// to about −3 and fades. Outside the stretcher's range by design. The tail starts at the
    /// position the warp map reached; the first point should hold the pitch being heard (the
    /// playback ratio on a deck reading its source directly, 1 on a stretching deck, which
    /// keeps pitch), so the hand-over is seamless. The clip's warp map still sets where the
    /// tail ends. No jump may come at or after the first point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub varispeed: Option<AutomationLane>,
    /// Per-stem gains. Ignored by the engine until stems exist (M6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stems: Option<StemLanes>,
}

/// Per-stem gain lanes, linear amplitude.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StemLanes {
    /// Drums.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drums: Option<AutomationLane>,
    /// Bass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bass: Option<AutomationLane>,
    /// Vocals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocals: Option<AutomationLane>,
    /// Everything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<AutomationLane>,
}

/// Master-bus automation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MasterLanes {
    /// Master gain before the limiter, linear amplitude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain: Option<AutomationLane>,
    /// Riser level (ADR 0025): band-passed noise added to the master bus before the master
    /// gain, as linear RMS (0.1 is −20 dBFS). The build before a drop: the noise swells while
    /// its band climbs, and stops on the one. The only sound the engine makes that is not in a
    /// song: use it sparingly and well under the music. Requires `riser_hz`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub riser_level: Option<AutomationLane>,
    /// Centre of the riser's band-pass, in Hz: swept up (exponentially) over the build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub riser_hz: Option<AutomationLane>,
}

/// Every automatable parameter, for validation and defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaneParam {
    /// [`DeckLanes::gain`].
    Gain,
    /// [`DeckLanes::eq_low`].
    EqLow,
    /// [`DeckLanes::eq_mid`].
    EqMid,
    /// [`DeckLanes::eq_high`].
    EqHigh,
    /// [`DeckLanes::hpf_hz`].
    HpfHz,
    /// [`DeckLanes::lpf_hz`].
    LpfHz,
    /// [`DeckLanes::filter_q`].
    FilterQ,
    /// [`DeckLanes::echo_send`].
    EchoSend,
    /// [`DeckLanes::echo_feedback`].
    EchoFeedback,
    /// [`DeckLanes::echo_delay_samples`].
    EchoDelaySamples,
    /// [`DeckLanes::pitch_semitones`].
    PitchSemitones,
    /// A [`StemLanes`] gain.
    StemGain(Stem),
    /// [`DeckLanes::echo_hold`].
    EchoHold,
    /// [`DeckLanes::echo_return`].
    EchoReturn,
    /// [`DeckLanes::reverb_send`].
    ReverbSend,
    /// [`DeckLanes::varispeed`].
    Varispeed,
    /// [`MasterLanes::gain`].
    MasterGain,
    /// [`MasterLanes::riser_level`].
    RiserLevel,
    /// [`MasterLanes::riser_hz`].
    RiserHz,
}

impl LaneParam {
    /// Name used in error messages, matching the JSON field.
    pub const fn name(self) -> &'static str {
        match self {
            LaneParam::Gain => "gain",
            LaneParam::EqLow => "eq_low",
            LaneParam::EqMid => "eq_mid",
            LaneParam::EqHigh => "eq_high",
            LaneParam::HpfHz => "hpf_hz",
            LaneParam::LpfHz => "lpf_hz",
            LaneParam::FilterQ => "filter_q",
            LaneParam::EchoSend => "echo_send",
            LaneParam::EchoFeedback => "echo_feedback",
            LaneParam::EchoDelaySamples => "echo_delay_samples",
            LaneParam::PitchSemitones => "pitch_semitones",
            LaneParam::StemGain(Stem::Drums) => "stems.drums",
            LaneParam::StemGain(Stem::Bass) => "stems.bass",
            LaneParam::StemGain(Stem::Vocals) => "stems.vocals",
            LaneParam::StemGain(Stem::Other) => "stems.other",
            LaneParam::EchoHold => "echo_hold",
            LaneParam::EchoReturn => "echo_return",
            LaneParam::ReverbSend => "reverb_send",
            LaneParam::Varispeed => "varispeed",
            LaneParam::MasterGain => "master.gain",
            LaneParam::RiserLevel => "master.riser_level",
            LaneParam::RiserHz => "master.riser_hz",
        }
    }

    /// Value used when the lane is absent. `None` means "bypassed" (filters).
    pub const fn neutral(self) -> Option<f32> {
        match self {
            LaneParam::Gain
            | LaneParam::EqLow
            | LaneParam::EqMid
            | LaneParam::EqHigh
            | LaneParam::StemGain(_)
            | LaneParam::EchoReturn
            | LaneParam::MasterGain => Some(1.0),
            LaneParam::FilterQ => Some(std::f32::consts::FRAC_1_SQRT_2),
            LaneParam::EchoSend
            | LaneParam::EchoFeedback
            | LaneParam::PitchSemitones
            | LaneParam::EchoHold
            | LaneParam::ReverbSend
            | LaneParam::RiserLevel => Some(0.0),
            LaneParam::HpfHz
            | LaneParam::LpfHz
            | LaneParam::EchoDelaySamples
            | LaneParam::Varispeed
            | LaneParam::RiserHz => None,
        }
    }

    /// Valid value range `[lo, hi]` at `sample_rate_hz`.
    pub fn range(self, sample_rate_hz: u32) -> (f32, f32) {
        let nyquist = sample_rate_hz as f32 / 2.0;
        match self {
            // Up to +12 dB.
            LaneParam::Gain
            | LaneParam::EqLow
            | LaneParam::EqMid
            | LaneParam::EqHigh
            | LaneParam::StemGain(_)
            | LaneParam::MasterGain => (0.0, 4.0),
            LaneParam::HpfHz | LaneParam::LpfHz => (1.0, nyquist),
            LaneParam::EchoHold | LaneParam::EchoReturn | LaneParam::ReverbSend => (0.0, 1.0),
            // Four times native speed either way: a spin-back's pull.
            LaneParam::Varispeed => (-4.0, 4.0),
            // At most −10 dBFS RMS: never a wall of noise.
            LaneParam::RiserLevel => (0.0, 0.32),
            LaneParam::RiserHz => (20.0, nyquist),
            LaneParam::FilterQ => (0.1, 20.0),
            LaneParam::EchoSend => (0.0, 1.0),
            LaneParam::EchoFeedback => (0.0, 0.99),
            // Up to 8 seconds of delay.
            LaneParam::EchoDelaySamples => (1.0, sample_rate_hz as f32 * 8.0),
            LaneParam::PitchSemitones => (-12.0, 12.0),
        }
    }
}

impl DeckLanes {
    /// Every present lane with its parameter.
    pub fn iter(&self) -> impl Iterator<Item = (LaneParam, &AutomationLane)> {
        let stems = self.stems.as_ref();
        [
            (LaneParam::Gain, self.gain.as_ref()),
            (LaneParam::EqLow, self.eq_low.as_ref()),
            (LaneParam::EqMid, self.eq_mid.as_ref()),
            (LaneParam::EqHigh, self.eq_high.as_ref()),
            (LaneParam::HpfHz, self.hpf_hz.as_ref()),
            (LaneParam::LpfHz, self.lpf_hz.as_ref()),
            (LaneParam::FilterQ, self.filter_q.as_ref()),
            (LaneParam::EchoSend, self.echo_send.as_ref()),
            (LaneParam::EchoFeedback, self.echo_feedback.as_ref()),
            (
                LaneParam::EchoDelaySamples,
                self.echo_delay_samples.as_ref(),
            ),
            (LaneParam::PitchSemitones, self.pitch_semitones.as_ref()),
            (LaneParam::EchoHold, self.echo_hold.as_ref()),
            (LaneParam::EchoReturn, self.echo_return.as_ref()),
            (LaneParam::ReverbSend, self.reverb_send.as_ref()),
            (LaneParam::Varispeed, self.varispeed.as_ref()),
            (
                LaneParam::StemGain(Stem::Drums),
                stems.and_then(|s| s.drums.as_ref()),
            ),
            (
                LaneParam::StemGain(Stem::Bass),
                stems.and_then(|s| s.bass.as_ref()),
            ),
            (
                LaneParam::StemGain(Stem::Vocals),
                stems.and_then(|s| s.vocals.as_ref()),
            ),
            (
                LaneParam::StemGain(Stem::Other),
                stems.and_then(|s| s.other.as_ref()),
            ),
        ]
        .into_iter()
        .filter_map(|(param, lane)| lane.map(|lane| (param, lane)))
    }
}

/// Structural limits a timeline is validated against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimelineLimits {
    /// Number of deck slots.
    pub decks: u8,
    /// Slowest playback ratio of any warp segment.
    pub min_ratio: f64,
    /// Fastest playback ratio of any warp segment.
    pub max_ratio: f64,
    /// Most jump anchors one clip may hold (ADR 0025).
    pub max_jumps: usize,
    /// Least output time between a clip's start and its first jump, and between two jumps,
    /// in milliseconds. At the slowest ratio it leaves room for the engine's jump crossfade
    /// (at most 10 ms of source), so two crossfades never overlap.
    pub min_jump_spacing_ms: f64,
    /// Longest varispeed tail (from a clip's `varispeed` lane's first point to the clip's
    /// end), in milliseconds (ADR 0025). The engine keeps a checkpoint of the tail's position
    /// every few milliseconds, worked out when the timeline is prepared.
    pub max_varispeed_ms: f64,
}

impl Default for TimelineLimits {
    /// Hard engine limits. The planner applies the tighter musical limits from its config.
    fn default() -> Self {
        Self {
            decks: 4,
            min_ratio: 0.5,
            max_ratio: 2.0,
            max_jumps: 128,
            min_jump_spacing_ms: 20.0,
            max_varispeed_ms: 30_000.0,
        }
    }
}

/// A timeline that is malformed or violates the engine's limits.
#[derive(Debug, thiserror::Error)]
pub enum TimelineError {
    /// Not valid JSON for this schema.
    #[error("timeline JSON does not parse: {0}")]
    Json(#[from] serde_json::Error),
    /// A schema version this build does not understand.
    #[error(
        "timeline schema version {found} is not supported (expected {TIMELINE_SCHEMA_VERSION})"
    )]
    UnsupportedVersion {
        /// Version found.
        found: u32,
    },
    /// Sample rate is zero.
    #[error("sample_rate_hz must be positive")]
    ZeroSampleRate,
    /// Deck slot out of range.
    #[error("clip {clip}: deck {deck} is outside 0..{decks}")]
    DeckOutOfRange {
        /// Clip index.
        clip: usize,
        /// Deck given.
        deck: u8,
        /// Number of decks.
        decks: u8,
    },
    /// A warp map is too short or not strictly increasing.
    #[error("clip {clip}: warp anchor {anchor}: {reason}")]
    BadWarp {
        /// Clip index.
        clip: usize,
        /// Anchor index.
        anchor: usize,
        /// What is wrong.
        reason: String,
    },
    /// Two clips on one deck overlap.
    #[error("clips {first} and {second} overlap on deck {deck}")]
    DeckOverlap {
        /// Deck.
        deck: u8,
        /// Earlier clip index.
        first: usize,
        /// Later clip index.
        second: usize,
    },
    /// A lane point is invalid.
    #[error("{owner}: lane `{lane}` point {point}: {reason}")]
    BadLane {
        /// `clip N` or `master`.
        owner: String,
        /// Lane name.
        lane: &'static str,
        /// Point index.
        point: usize,
        /// What is wrong.
        reason: String,
    },
    /// A lane requires another lane that is missing.
    #[error("clip {clip}: lane `{lane}` requires lane `{requires}`")]
    MissingLane {
        /// Clip index.
        clip: usize,
        /// The lane present.
        lane: &'static str,
        /// The lane it needs.
        requires: &'static str,
    },
    /// A master lane requires another master lane that is missing.
    #[error("master: lane `{lane}` requires lane `{requires}`")]
    MissingMasterLane {
        /// The lane present.
        lane: &'static str,
        /// The lane it needs.
        requires: &'static str,
    },
    /// A varispeed lane is placed where the deck cannot follow it.
    #[error("clip {clip}: lane `varispeed`: {reason}")]
    BadVarispeed {
        /// Clip index.
        clip: usize,
        /// What is wrong.
        reason: String,
    },
    /// A clip's `sources` is empty or names a stem twice.
    #[error("clip {clip}: sources: {reason}")]
    BadSources {
        /// Clip index.
        clip: usize,
        /// What is wrong.
        reason: String,
    },
    /// The same track sounds on two decks at once over the same stems and the same part of
    /// the track (EN-02: allowed only when the clips name disjoint stems or play disjoint
    /// spans of the track).
    #[error(
        "clips {first} and {second} play the same track at once on two decks, over the same \
         stems and the same part of it"
    )]
    SameTrackTwice {
        /// Earlier clip index.
        first: usize,
        /// Later clip index.
        second: usize,
    },
    /// A song split over two decks (clips of one track naming disjoint stems over the same
    /// part of it) is stretched or pitched (EN-02: a split song plays at its own tempo).
    #[error(
        "clip {clip}: one passage of a track split over two decks must play at its own tempo \
         and pitch"
    )]
    SplitStretched {
        /// The clip that is stretched or pitched.
        clip: usize,
    },
    /// Trim gain is not finite or out of range.
    #[error("clip {clip}: trim_db {value} outside [-60, 24]")]
    BadTrim {
        /// Clip index.
        clip: usize,
        /// Value given.
        value: f32,
    },
}

impl Timeline {
    /// Parses and validates a timeline.
    pub fn from_json(text: &str, limits: &TimelineLimits) -> Result<Self, TimelineError> {
        let timeline: Timeline = serde_json::from_str(text)?;
        timeline.validate(limits)?;
        Ok(timeline)
    }

    /// Serializes to pretty-printed JSON. Equal timelines always produce identical text.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Checks every structural rule of the format.
    pub fn validate(&self, limits: &TimelineLimits) -> Result<(), TimelineError> {
        if self.schema_version != TIMELINE_SCHEMA_VERSION {
            return Err(TimelineError::UnsupportedVersion {
                found: self.schema_version,
            });
        }
        if self.sample_rate_hz == 0 {
            return Err(TimelineError::ZeroSampleRate);
        }
        for (i, clip) in self.clips.iter().enumerate() {
            if clip.deck >= limits.decks {
                return Err(TimelineError::DeckOutOfRange {
                    clip: i,
                    deck: clip.deck,
                    decks: limits.decks,
                });
            }
            if !(clip.trim_db.is_finite() && (-60.0..=24.0).contains(&clip.trim_db)) {
                return Err(TimelineError::BadTrim {
                    clip: i,
                    value: clip.trim_db,
                });
            }
            validate_warp(i, &clip.warp, limits, self.sample_rate_hz)?;
            if let Some(sources) = &clip.sources {
                let reason = if sources.is_empty() {
                    Some("names no stem")
                } else if sources
                    .iter()
                    .enumerate()
                    .any(|(k, s)| sources[..k].contains(s))
                {
                    Some("names a stem twice")
                } else {
                    None
                };
                if let Some(reason) = reason {
                    return Err(TimelineError::BadSources {
                        clip: i,
                        reason: reason.to_owned(),
                    });
                }
            }
        }
        self.check_same_track()?;
        let owned = self.ownership_intervals()?;
        for (i, clip) in self.clips.iter().enumerate() {
            let owner = format!("clip {i}");
            let (start, end) = owned[i];
            for (param, lane) in clip.lanes.iter() {
                validate_lane(&owner, param, lane, self.sample_rate_hz, start, end)?;
            }
            let echo = [
                ("echo_send", clip.lanes.echo_send.is_some()),
                ("echo_hold", clip.lanes.echo_hold.is_some()),
                ("echo_return", clip.lanes.echo_return.is_some()),
            ];
            for (lane, present) in echo {
                if present && clip.lanes.echo_delay_samples.is_none() {
                    return Err(TimelineError::MissingLane {
                        clip: i,
                        lane,
                        requires: "echo_delay_samples",
                    });
                }
            }
            if let Some(lane) = &clip.lanes.varispeed {
                validate_varispeed(i, clip, lane, limits, self.sample_rate_hz)?;
            }
        }
        for (param, lane) in [
            (LaneParam::MasterGain, &self.master.gain),
            (LaneParam::RiserLevel, &self.master.riser_level),
            (LaneParam::RiserHz, &self.master.riser_hz),
        ] {
            if let Some(lane) = lane {
                validate_lane("master", param, lane, self.sample_rate_hz, 0, u64::MAX)?;
            }
        }
        if self.master.riser_level.is_some() && self.master.riser_hz.is_none() {
            return Err(TimelineError::MissingMasterLane {
                lane: "riser_level",
                requires: "riser_hz",
            });
        }
        Ok(())
    }

    /// Two clips of one track that sound at once (their warp spans overlap in output time)
    /// must name disjoint stems or play disjoint spans of the track (EN-02).
    fn check_same_track(&self) -> Result<(), TimelineError> {
        for (j, b) in self.clips.iter().enumerate() {
            for (i, a) in self.clips[..j].iter().enumerate() {
                if a.media.track_id != b.media.track_id || a.deck == b.deck {
                    continue;
                }
                let (Some((a0, a1)), Some((b0, b1))) = (a.warp.span(), b.warp.span()) else {
                    continue;
                };
                if a1 < b0 || b1 < a0 {
                    continue;
                }
                let disjoint_stems = Stem::ALL.iter().all(|&s| !(a.plays(s) && b.plays(s)));
                let disjoint_source = match (a.source_range(), b.source_range()) {
                    (Some((alo, ahi)), Some((blo, bhi))) => ahi < blo || bhi < alo,
                    _ => true,
                };
                if disjoint_source {
                    continue;
                }
                if !disjoint_stems {
                    return Err(TimelineError::SameTrackTwice {
                        first: i,
                        second: j,
                    });
                }
                // One passage split over two decks: each part through its own stretcher does
                // not add up to the song (EN-02 measured +2 to +3 dB of residual), so a split
                // song plays at its own tempo and pitch; the other song does the stretching.
                if let Some(k) = [(i, a), (j, b)].into_iter().find(|(_, c)| !c.is_native()) {
                    return Err(TimelineError::SplitStretched { clip: k.0 });
                }
            }
        }
        Ok(())
    }

    /// For each clip, the output interval `[start, end)` during which it owns its deck.
    fn ownership_intervals(&self) -> Result<Vec<(u64, u64)>, TimelineError> {
        let mut by_deck: Vec<(u8, u64, usize)> = self
            .clips
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.warp.span().map(|(start, _)| (c.deck, start, i)))
            .collect();
        by_deck.sort_unstable();
        let mut owned = vec![(0, u64::MAX); self.clips.len()];
        for (i, clip) in self.clips.iter().enumerate() {
            if let Some((start, _)) = clip.warp.span() {
                owned[i].0 = start;
            }
        }
        for pair in by_deck.windows(2) {
            let (deck_a, _, a) = pair[0];
            let (deck_b, start_b, b) = pair[1];
            if deck_a != deck_b {
                continue;
            }
            let end_a = self.clips[a].warp.span().map_or(0, |(_, end)| end);
            if start_b <= end_a {
                return Err(TimelineError::DeckOverlap {
                    deck: deck_a,
                    first: a,
                    second: b,
                });
            }
            owned[a].1 = start_b;
        }
        Ok(owned)
    }
}

fn validate_warp(
    clip: usize,
    warp: &WarpMap,
    limits: &TimelineLimits,
    sample_rate_hz: u32,
) -> Result<(), TimelineError> {
    let bad = |anchor: usize, reason: String| TimelineError::BadWarp {
        clip,
        anchor,
        reason,
    };
    if warp.anchors.len() < 2 {
        return Err(bad(0, "a warp map needs at least two anchors".to_owned()));
    }
    let last = warp.anchors.len() - 1;
    let spacing = limits.min_jump_spacing_ms / 1e3 * f64::from(sample_rate_hz);
    let mut jumps = 0usize;
    let mut since = warp.anchors[0].output_sample;
    for (i, anchor) in warp.anchors.iter().enumerate() {
        if !anchor.source_frame.is_finite() || anchor.source_frame < 0.0 {
            return Err(bad(
                i,
                "source_frame must be finite and non-negative".to_owned(),
            ));
        }
        let Some(to) = anchor.jump_to else {
            continue;
        };
        if !to.is_finite() || to < 0.0 {
            return Err(bad(i, "jump_to must be finite and non-negative".to_owned()));
        }
        if i == 0 || i == last {
            return Err(bad(
                i,
                "the first and last anchors cannot be jumps".to_owned(),
            ));
        }
        jumps += 1;
        if jumps > limits.max_jumps {
            return Err(bad(
                i,
                format!("more than {} jumps in one clip", limits.max_jumps),
            ));
        }
        if (anchor.output_sample.saturating_sub(since) as f64) < spacing {
            return Err(bad(
                i,
                format!(
                    "a jump less than {} ms after the clip's start or the previous jump",
                    limits.min_jump_spacing_ms
                ),
            ));
        }
        since = anchor.output_sample;
    }
    for (i, pair) in warp.anchors.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let from = a.leaves_from();
        if b.output_sample <= a.output_sample || b.source_frame <= from {
            return Err(bad(
                i + 1,
                "anchors must strictly increase in output_sample and source_frame (between jumps)"
                    .to_owned(),
            ));
        }
        let ratio = (b.source_frame - from) / (b.output_sample - a.output_sample) as f64;
        if !(limits.min_ratio..=limits.max_ratio).contains(&ratio) {
            return Err(bad(
                i + 1,
                format!(
                    "playback ratio {ratio} outside [{}, {}]",
                    limits.min_ratio, limits.max_ratio
                ),
            ));
        }
    }
    Ok(())
}

/// A varispeed tail starts inside the clip's span, after its last jump, and is not too long.
fn validate_varispeed(
    clip_index: usize,
    clip: &Clip,
    lane: &AutomationLane,
    limits: &TimelineLimits,
    sample_rate_hz: u32,
) -> Result<(), TimelineError> {
    let bad = |reason: String| TimelineError::BadVarispeed {
        clip: clip_index,
        reason,
    };
    let (Some(first), Some((start, end))) = (lane.points.first(), clip.warp.span()) else {
        return Ok(());
    };
    if first.at < start || first.at >= end {
        return Err(bad(format!(
            "its first point at {} is outside the clip's span [{start}, {end})",
            first.at
        )));
    }
    if clip.warp.jumps().any(|a| a.output_sample >= first.at) {
        return Err(bad(format!(
            "a jump at or after its first point at {}",
            first.at
        )));
    }
    let longest = limits.max_varispeed_ms / 1e3 * f64::from(sample_rate_hz);
    if (end - first.at) as f64 > longest {
        return Err(bad(format!(
            "its tail is longer than {} ms",
            limits.max_varispeed_ms
        )));
    }
    Ok(())
}

fn validate_lane(
    owner: &str,
    param: LaneParam,
    lane: &AutomationLane,
    sample_rate_hz: u32,
    owned_start: u64,
    owned_end: u64,
) -> Result<(), TimelineError> {
    let bad = |point: usize, reason: String| TimelineError::BadLane {
        owner: owner.to_owned(),
        lane: param.name(),
        point,
        reason,
    };
    if lane.points.is_empty() {
        return Err(bad(0, "a lane needs at least one point".to_owned()));
    }
    let (lo, hi) = param.range(sample_rate_hz);
    for (i, p) in lane.points.iter().enumerate() {
        if !(p.value.is_finite() && p.value >= lo && p.value <= hi) {
            return Err(bad(i, format!("value {} outside [{lo}, {hi}]", p.value)));
        }
        if p.at < owned_start || p.at >= owned_end {
            return Err(bad(
                i,
                format!(
                    "at {} is outside the clip's deck ownership [{owned_start}, {owned_end})",
                    p.at
                ),
            ));
        }
    }
    for (i, pair) in lane.points.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        if b.at <= a.at {
            return Err(bad(
                i + 1,
                "points must strictly increase in `at`".to_owned(),
            ));
        }
        if a.shape == CurveShape::Exponential && !(a.value > 0.0 && b.value > 0.0) {
            return Err(bad(
                i,
                "exponential segments need positive values at both ends".to_owned(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
