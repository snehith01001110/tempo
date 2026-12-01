//! Compiling a set plan into a [`Timeline`]: warp maps and automation lanes in output samples.
//!
//! Tracks play exactly at native speed (two-anchor segments with ratio 1, which the engine
//! renders on its bypass path) except inside synced transitions, where every beat gets an
//! anchor on the shared beat clock.

use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::timeline::{
    AutomationLane, Clip, CurveShape, DeckLanes, LanePoint, MasterLanes, MediaRef,
    TIMELINE_SCHEMA_VERSION, Timeline, TimelineLimits, WarpAnchor, WarpMap,
};
use dj_core::transition::{TemplateKind, TempoPlan, TransitionSpec};

use crate::PlanError;
use crate::clock::SyncClock;
use crate::sequence::{Planner, SetPlan};
use crate::track::Prepared;

/// Pre-roll before an unsynced entry point, so B's first attack is never cut, in seconds.
const ENTRY_PREROLL_S: f64 = 0.02;
/// How long A's dry signal takes to stop at an echo-out pivot, in seconds.
const ECHO_DRY_STOP_S: f64 = 0.01;
/// Filter fully open, in Hz.
const FILTER_OPEN_HZ: f32 = 20.0;
const LPF_OPEN_HZ: f32 = 20_000.0;

/// Where a track sits in the compiled set.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedTrack {
    /// Track.
    pub track: TrackId,
    /// Deck slot.
    pub deck: u8,
    /// Output time its audio starts, in seconds.
    pub start_s: f64,
    /// Output time its audio ends, in seconds.
    pub end_s: f64,
}

/// Where a transition sits in the compiled set.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedTransition {
    /// Template used.
    pub template: TemplateKind,
    /// Outgoing track.
    pub from: TrackId,
    /// Incoming track.
    pub to: TrackId,
    /// Output time the transition starts changing anything audible (including a tempo ramp),
    /// in seconds.
    pub start_s: f64,
    /// Output time of the pivot, in seconds.
    pub pivot_s: f64,
    /// Output time the transition is over (including an echo tail), in seconds.
    pub end_s: f64,
}

/// A compiled set.
#[derive(Clone, Debug, PartialEq)]
pub struct Compiled {
    /// What the engine plays.
    pub timeline: Timeline,
    /// Tracks in play order.
    pub tracks: Vec<PlacedTrack>,
    /// Transitions in order.
    pub transitions: Vec<PlacedTransition>,
}

#[derive(Default)]
struct LaneB(Vec<LanePoint>);

impl LaneB {
    fn at(&mut self, at: u64, value: f32, shape: CurveShape) {
        if let Some(last) = self.0.last_mut() {
            if at < last.at {
                return;
            }
            if at == last.at {
                last.value = value;
                last.shape = shape;
                return;
            }
        }
        self.0.push(LanePoint { at, value, shape });
    }

    fn build(self) -> Option<AutomationLane> {
        (!self.0.is_empty()).then_some(AutomationLane { points: self.0 })
    }
}

#[derive(Default)]
struct Lanes {
    gain: LaneB,
    eq_low: LaneB,
    hpf: LaneB,
    lpf: LaneB,
    send: LaneB,
    feedback: LaneB,
    delay: LaneB,
    pitch: LaneB,
}

struct ClipB {
    deck: u8,
    track: TrackId,
    trim_db: f32,
    anchors: Vec<WarpAnchor>,
    lanes: Lanes,
    sr: f64,
}

impl ClipB {
    fn new(deck: u8, track: &Prepared, out: u64, src_s: f64, sr: f64) -> Self {
        Self {
            deck,
            track: track.id(),
            trim_db: track.trim_db,
            anchors: vec![WarpAnchor {
                output_sample: out,
                source_frame: (src_s * sr).max(0.0),
            }],
            lanes: Lanes::default(),
            sr,
        }
    }

    fn last(&self) -> WarpAnchor {
        // A clip always has its first anchor.
        self.anchors[self.anchors.len() - 1]
    }

    /// Output sample (fractional) at which native playback reaches source time `src_s`.
    fn native_out(&self, src_s: f64) -> f64 {
        let last = self.last();
        last.output_sample as f64 + (src_s * self.sr - last.source_frame)
    }

    /// Continues native playback up to output sample `out`.
    fn native_to(&mut self, out: u64) {
        let last = self.last();
        if out > last.output_sample {
            self.anchors.push(WarpAnchor {
                output_sample: out,
                source_frame: last.source_frame + (out - last.output_sample) as f64,
            });
        }
    }

    /// Adds an anchor if it moves forward in both coordinates.
    fn anchor(&mut self, out: u64, src_s: f64) {
        let last = self.last();
        let source_frame = src_s * self.sr;
        if out > last.output_sample && source_frame > last.source_frame {
            self.anchors.push(WarpAnchor {
                output_sample: out,
                source_frame,
            });
        }
    }

    fn end_s(&self) -> f64 {
        self.last().output_sample as f64 / self.sr
    }

    fn build(self) -> Clip {
        let l = self.lanes;
        Clip {
            deck: self.deck,
            media: MediaRef {
                track_id: self.track,
                path: None,
            },
            trim_db: self.trim_db,
            warp: WarpMap {
                anchors: self.anchors,
            },
            lanes: DeckLanes {
                gain: l.gain.build(),
                eq_low: l.eq_low.build(),
                hpf_hz: l.hpf.build(),
                lpf_hz: l.lpf.build(),
                echo_send: l.send.build(),
                echo_feedback: l.feedback.build(),
                echo_delay_samples: l.delay.build(),
                pitch_semitones: l.pitch.build(),
                ..DeckLanes::default()
            },
        }
    }
}

fn smp(seconds: f64, sr: f64) -> u64 {
    (seconds * sr).round().max(0.0) as u64
}

/// Compiles `plan` into a timeline at the engine's sample rate.
pub fn compile(planner: &Planner, plan: &SetPlan, config: &Config) -> Result<Compiled, PlanError> {
    let sr_hz = config.engine.sample_rate_hz;
    let sr = f64::from(sr_hz);
    let decks = config.engine.decks.max(2);
    let cfg = planner.config();
    let get = |id: TrackId| planner.prepared(id).ok_or(PlanError::UnknownTrack(id));
    let first = get(plan.first)?;
    let mut clips = vec![ClipB::new(0, first, 0, plan.first_start_s, sr)];
    let mut placed_transitions = Vec::with_capacity(plan.steps.len());
    for (i, step) in plan.steps.iter().enumerate() {
        let spec = &step.transition;
        let a = get(spec.outgoing)?;
        let b = get(spec.incoming)?;
        let deck = ((i + 1) % usize::from(decks)) as u8;
        let a_clip = clips.last_mut().ok_or(PlanError::NoTracks)?;
        let (b_clip, placed) = match spec.tempo {
            TempoPlan::Synced { beats_ratio, .. } => {
                synced(a_clip, a, b, spec, beats_ratio, deck, cfg, sr)?
            }
            TempoPlan::Native => unsynced(a_clip, a, b, spec, deck, cfg, sr),
        };
        placed_transitions.push(placed);
        clips.push(b_clip);
    }
    // The last track plays to its end.
    if let (Some(last_clip), Some(last_id)) = (clips.last_mut(), plan.order().last().copied()) {
        let end = get(last_id)?.audible().1;
        let out = last_clip.native_out(end).round().max(0.0) as u64;
        last_clip.native_to(out);
    }
    let mut placed_tracks = Vec::with_capacity(clips.len());
    for c in &clips {
        let start = c.anchors[0].output_sample as f64 / sr;
        placed_tracks.push(PlacedTrack {
            track: c.track,
            deck: c.deck,
            start_s: start,
            end_s: c.end_s(),
        });
    }
    let timeline = Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: sr_hz,
        revision: 1,
        start_sample: 0,
        clips: clips.into_iter().map(ClipB::build).collect(),
        master: MasterLanes::default(),
    };
    let limits = TimelineLimits {
        decks,
        ..TimelineLimits::default()
    };
    timeline.validate(&limits).map_err(PlanError::Timeline)?;
    Ok(Compiled {
        timeline,
        tracks: placed_tracks,
        transitions: placed_transitions,
    })
}

#[allow(clippy::too_many_arguments)]
fn synced(
    a_clip: &mut ClipB,
    a: &Prepared,
    b: &Prepared,
    spec: &TransitionSpec,
    ratio: f64,
    deck: u8,
    cfg: &dj_core::config::PlannerConfig,
    sr: f64,
) -> Result<(ClipB, PlacedTransition), PlanError> {
    let infeasible = || PlanError::Infeasible(spec.outgoing, spec.incoming);
    let a0 = spec
        .outgoing_bar
        .and_then(|bar| a.downbeat_index(bar))
        .ok_or_else(infeasible)?;
    let b0 = spec
        .incoming_bar
        .and_then(|bar| b.downbeat_index(bar))
        .ok_or_else(infeasible)?;
    let clock = SyncClock::new(
        a,
        a0,
        b,
        b0,
        ratio,
        spec.length_beats,
        cfg.tempo.ramp_max_change_per_bar,
    )
    .ok_or_else(infeasible)?;
    let before = f64::from(clock.before);
    let len = f64::from(clock.length);
    let start_out = a_clip.native_out(clock.a_ramp_start(a).ok_or_else(infeasible)?);
    // Output sample of master beat m.
    let tau = |m: f64| start_out + clock.time_of(0.0, m) * sr;
    let at = |m: f64| tau(m).round().max(0.0) as u64;
    // A: native up to the ramp, then one anchor per beat through the overlap.
    a_clip.native_to(at(-before));
    for k in (-(clock.before as i64) + 1)..=i64::from(clock.length) {
        let src = a.beat_time(a0 as f64 + k as f64).ok_or_else(infeasible)?;
        a_clip.anchor(at(k as f64), src);
    }
    // B: one anchor per B beat from the pivot to the end of the ramp.
    let b_start = b.beat_time(b0 as f64).ok_or_else(infeasible)?;
    let mut b_clip = ClipB::new(deck, b, at(0.0), b_start, sr);
    let last_m = len + f64::from(clock.after);
    let b_beats = (ratio * last_m).floor() as i64;
    for j in 1..=b_beats {
        let m = j as f64 / ratio;
        let src = b.beat_time(b0 as f64 + j as f64).ok_or_else(infeasible)?;
        b_clip.anchor(at(m), src);
    }
    let end_src = b
        .beat_time(b0 as f64 + ratio * last_m)
        .ok_or_else(infeasible)?;
    b_clip.anchor(at(last_m), end_src);
    if spec.pitch_shift_semitones != 0 {
        b_clip.lanes.pitch.at(
            at(0.0),
            f32::from(spec.pitch_shift_semitones),
            CurveShape::Hold,
        );
    }
    let tr = &cfg.transitions;
    match spec.template {
        TemplateKind::QuickBlend => {
            let mid = (len / 2.0).floor();
            a_clip
                .lanes
                .hpf
                .at(at(0.0), FILTER_OPEN_HZ, CurveShape::Exponential);
            a_clip
                .lanes
                .hpf
                .at(at(len), tr.quick_blend_hpf_hz, CurveShape::Hold);
            a_clip
                .lanes
                .eq_low
                .at(at(mid - 1.0), 1.0, CurveShape::Linear);
            a_clip.lanes.eq_low.at(at(mid), 0.0, CurveShape::Hold);
            a_clip.lanes.gain.at(at(mid), 1.0, CurveShape::EqualPower);
            a_clip.lanes.gain.at(at(len), 0.0, CurveShape::Hold);
            b_clip.lanes.gain.at(at(0.0), 0.0, CurveShape::EqualPower);
            b_clip.lanes.gain.at(at(mid), 1.0, CurveShape::Hold);
            b_clip.lanes.eq_low.at(at(0.0), 0.0, CurveShape::Hold);
            b_clip
                .lanes
                .eq_low
                .at(at(mid - 1.0), 0.0, CurveShape::Linear);
            b_clip.lanes.eq_low.at(at(mid), 1.0, CurveShape::Hold);
        }
        _ => {
            // Bass swap at the overlap's midpoint, on a bar line.
            let beats_per_bar = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1)));
            let swap = ((len / 2.0) / beats_per_bar).floor().max(1.0) * beats_per_bar;
            let swap_len = tr.bass_swap_beats.clamp(0.0, swap);
            let level = tr.blend_incoming_level;
            b_clip.lanes.gain.at(at(0.0), 0.0, CurveShape::EqualPower);
            b_clip.lanes.gain.at(at(swap), level, CurveShape::Linear);
            b_clip.lanes.gain.at(at(len), 1.0, CurveShape::Hold);
            b_clip.lanes.eq_low.at(at(0.0), 0.0, CurveShape::Hold);
            b_clip
                .lanes
                .eq_low
                .at(at(swap - swap_len), 0.0, CurveShape::Linear);
            b_clip.lanes.eq_low.at(at(swap), 1.0, CurveShape::Hold);
            a_clip
                .lanes
                .eq_low
                .at(at(swap - swap_len), 1.0, CurveShape::Linear);
            a_clip.lanes.eq_low.at(at(swap), 0.0, CurveShape::Hold);
            a_clip.lanes.gain.at(at(swap), 1.0, CurveShape::EqualPower);
            a_clip.lanes.gain.at(at(len), 0.0, CurveShape::Hold);
        }
    }
    let placed = PlacedTransition {
        template: spec.template,
        from: spec.outgoing,
        to: spec.incoming,
        start_s: tau(-before) / sr,
        pivot_s: tau(0.0) / sr,
        end_s: tau(last_m) / sr,
    };
    Ok((b_clip, placed))
}

fn unsynced(
    a_clip: &mut ClipB,
    a: &Prepared,
    b: &Prepared,
    spec: &TransitionSpec,
    deck: u8,
    cfg: &dj_core::config::PlannerConfig,
    sr: f64,
) -> (ClipB, PlacedTransition) {
    let tr = &cfg.transitions;
    let pivot = a_clip.native_out(spec.outgoing_s);
    let pivot_s = pivot / sr;
    let at = |s: f64| smp(s, sr);
    // B starts slightly before its entry point (never before its first frame).
    let pre = ENTRY_PREROLL_S.min(spec.incoming_s.max(0.0));
    let mut b_clip = ClipB::new(deck, b, at(pivot_s - pre), spec.incoming_s - pre, sr);
    let len_s = spec.length_s;
    let (start_s, a_stop_s, end_s) = match spec.template {
        TemplateKind::EchoOut => {
            let period = a.beat_period().unwrap_or(0.5);
            let build_start = pivot_s - f64::from(spec.length_beats) * period;
            let delay = (tr.echo_delay_beats * period * sr) as f32;
            let lanes = &mut a_clip.lanes;
            lanes
                .delay
                .at(at(build_start), delay.max(1.0), CurveShape::Hold);
            lanes
                .feedback
                .at(at(build_start), tr.echo_feedback, CurveShape::Hold);
            lanes.send.at(at(build_start), 0.0, CurveShape::Linear);
            lanes.send.at(at(pivot_s), tr.echo_send, CurveShape::Hold);
            lanes
                .gain
                .at(at(pivot_s - ECHO_DRY_STOP_S), 1.0, CurveShape::Linear);
            lanes.gain.at(at(pivot_s), 0.0, CurveShape::Hold);
            b_clip
                .lanes
                .gain
                .at(at(pivot_s - ECHO_DRY_STOP_S), 0.0, CurveShape::Linear);
            b_clip.lanes.gain.at(at(pivot_s), 1.0, CurveShape::Hold);
            (
                build_start,
                pivot_s + ECHO_DRY_STOP_S,
                pivot_s + tr.echo_tail_s,
            )
        }
        TemplateKind::CutOnOne => {
            let xf = len_s.max(1.0 / sr);
            a_clip
                .lanes
                .gain
                .at(at(pivot_s - xf), 1.0, CurveShape::EqualPower);
            a_clip.lanes.gain.at(at(pivot_s), 0.0, CurveShape::Hold);
            b_clip
                .lanes
                .gain
                .at(at(pivot_s - xf), 0.0, CurveShape::EqualPower);
            b_clip.lanes.gain.at(at(pivot_s), 1.0, CurveShape::Hold);
            (pivot_s - xf, pivot_s, pivot_s)
        }
        TemplateKind::FilterFade => {
            let end = pivot_s + len_s;
            let mid = pivot_s + len_s / 2.0;
            if b.beatless_until(spec.incoming_s).is_some() {
                // B's beatless intro rises while A's low-pass closes.
                a_clip
                    .lanes
                    .lpf
                    .at(at(pivot_s), LPF_OPEN_HZ, CurveShape::Exponential);
                a_clip
                    .lanes
                    .lpf
                    .at(at(end), tr.filter_closed_hz, CurveShape::Hold);
            } else {
                // A's beatless outro carries B in through an opening high-pass.
                b_clip
                    .lanes
                    .hpf
                    .at(at(pivot_s), tr.quick_blend_hpf_hz, CurveShape::Exponential);
                b_clip
                    .lanes
                    .hpf
                    .at(at(end), FILTER_OPEN_HZ, CurveShape::Hold);
                a_clip
                    .lanes
                    .lpf
                    .at(at(mid), LPF_OPEN_HZ, CurveShape::Exponential);
                a_clip
                    .lanes
                    .lpf
                    .at(at(end), tr.filter_closed_hz, CurveShape::Hold);
            }
            a_clip.lanes.gain.at(at(mid), 1.0, CurveShape::EqualPower);
            a_clip.lanes.gain.at(at(end), 0.0, CurveShape::Hold);
            b_clip
                .lanes
                .gain
                .at(at(pivot_s), 0.0, CurveShape::EqualPower);
            b_clip.lanes.gain.at(at(mid), 1.0, CurveShape::Hold);
            (pivot_s, end, end)
        }
        _ => {
            let end = pivot_s + len_s;
            a_clip
                .lanes
                .gain
                .at(at(pivot_s), 1.0, CurveShape::EqualPower);
            a_clip.lanes.gain.at(at(end), 0.0, CurveShape::Hold);
            b_clip
                .lanes
                .gain
                .at(at(pivot_s), 0.0, CurveShape::EqualPower);
            b_clip.lanes.gain.at(at(end), 1.0, CurveShape::Hold);
            (pivot_s, end, end)
        }
    };
    a_clip.native_to(at(a_stop_s));
    let placed = PlacedTransition {
        template: spec.template,
        from: spec.outgoing,
        to: spec.incoming,
        start_s,
        pivot_s,
        end_s,
    };
    (b_clip, placed)
}
