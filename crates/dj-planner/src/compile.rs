//! Compiling a set plan into a [`Timeline`]: warp maps and automation lanes in output samples.
//!
//! Tracks play exactly at native speed (two-anchor segments with ratio 1, which the engine
//! renders on its bypass path) except inside synced transitions, where every beat gets an
//! anchor on the shared beat clock.

use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::stems::Stem;
use dj_core::timeline::{
    AutomationLane, Clip, CurveShape, DeckLanes, LanePoint, MasterLanes, MediaRef,
    TIMELINE_SCHEMA_VERSION, Timeline, TimelineLimits, WarpAnchor, WarpMap,
};
use dj_core::transition::{
    AcapellaDirection, ClipRole, Declarations, FilterParams, FilterSweep, TemplateKind, TempoPlan,
    TransitionSpec,
};

use crate::PlanError;
use crate::clock::SyncClock;
use crate::sequence::{Planner, SetPlan};
use crate::track::Prepared;

/// Pre-roll before an unsynced entry point, so B's first attack is never cut, in seconds.
const ENTRY_PREROLL_S: f64 = 0.02;
/// How long A's dry signal takes to stop at an echo-out pivot, in seconds.
pub(crate) const ECHO_DRY_STOP_S: f64 = 0.01;
/// The outgoing track's fader is held up where the predicted mix would otherwise sag more
/// than this below the target level, in LU.
pub(crate) const FILL_TOLERANCE_LU: f64 = 1.5;
/// Spacing of fader points in unsynced fades, in seconds.
const FADE_STEP_S: f64 = 0.5;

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
    /// Output time the outgoing track is fully out, in seconds (the transition is running
    /// until then).
    pub outgoing_end_s: f64,
    /// Output time the transition is over (including an echo tail), in seconds.
    pub end_s: f64,
    /// The planner's prediction of the scorecard's S1 (hole, LU) and S2 (jump, dB) for this
    /// transition (TR-09), when both songs had what the prediction needs. The audit checks
    /// it against what it measures (S15).
    pub predicted: Option<(f64, f64)>,
    /// The planner's prediction of the scorecard's S5 (bass clash, beats) for this transition
    /// (TX-01), when both songs had the bass levels it needs.
    pub predicted_bass_clash_beats: Option<f64>,
    /// What the technique declares to the scorecard (ADR 0033): a build, a moment at the pivot.
    pub declares: Declarations,
    /// The clips of the timeline the transition holds, by index, with what each is to it
    /// (EN-02): its outgoing and incoming clips, and any it adds (a tease, an acapella, a
    /// loop; [`Compiled::add_clip`]).
    pub clips: Vec<(usize, ClipRole)>,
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

    /// Value at `at`, dropping every point from `at` on (`None` if the lane is empty).
    fn cut(&mut self, at: u64) -> Option<f32> {
        let lane = AutomationLane {
            points: self.0.clone(),
        };
        let value = lane.value_at(at)?;
        self.0.retain(|p| p.at < at);
        Some(value)
    }

    /// The lane, with points before `start` (where the clip takes its deck) moved to `start`;
    /// the latest value at that instant wins.
    fn build(self, start: u64) -> Option<AutomationLane> {
        let mut points: Vec<LanePoint> = Vec::with_capacity(self.0.len());
        for p in self.0 {
            let at = p.at.max(start);
            match points.last_mut() {
                Some(last) if last.at == at => *last = LanePoint { at, ..p },
                _ => points.push(LanePoint { at, ..p }),
            }
        }
        (!points.is_empty()).then_some(AutomationLane { points })
    }
}

#[derive(Default)]
struct Lanes {
    gain: LaneB,
    eq_low: LaneB,
    hpf: LaneB,
    lpf: LaneB,
    q: LaneB,
    send: LaneB,
    feedback: LaneB,
    delay: LaneB,
    pitch: LaneB,
    vocals: LaneB,
    eq_mid: LaneB,
    eq_high: LaneB,
    drums: LaneB,
    bass: LaneB,
    other: LaneB,
    hold: LaneB,
    ret: LaneB,
    reverb: LaneB,
    varispeed: LaneB,
}

impl Lanes {
    /// The lane of `stem`.
    fn stem(&mut self, stem: Stem) -> &mut LaneB {
        match stem {
            Stem::Drums => &mut self.drums,
            Stem::Bass => &mut self.bass,
            Stem::Vocals => &mut self.vocals,
            Stem::Other => &mut self.other,
        }
    }
}

/// Moves `lane` from `v0` at master beat `from` to `v1` at `to` (linear), holding `v1` after.
fn step(lane: &mut LaneB, at: &impl Fn(f64) -> u64, (from, to): (f64, f64), (v0, v1): (f32, f32)) {
    lane.at(at(from), v0, CurveShape::Linear);
    lane.at(at(to), v1, CurveShape::Hold);
}

struct ClipB {
    deck: u8,
    track: TrackId,
    trim_db: f32,
    anchors: Vec<WarpAnchor>,
    lanes: Lanes,
    sr: f64,
    /// The stems it plays (EN-02); `None` is the whole track.
    sources: Option<Vec<Stem>>,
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
                jump_to: None,
            }],
            lanes: Lanes::default(),
            sr,
            sources: None,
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

    /// Output sample (fractional) at which this clip plays source time `src_s`: through its
    /// anchors, natively beyond the last one.
    fn out_at(&self, src_s: f64) -> f64 {
        let s = src_s * self.sr;
        let last = self.last();
        if s >= last.source_frame {
            return self.native_out(src_s);
        }
        let after = self
            .anchors
            .partition_point(|a| a.source_frame <= s)
            .clamp(1, self.anchors.len() - 1);
        let (a, b) = (self.anchors[after - 1], self.anchors[after]);
        let x = (s - a.source_frame) / (b.source_frame - a.source_frame).max(1e-9);
        a.output_sample as f64 + x * (b.output_sample - a.output_sample) as f64
    }

    /// Ends the clip at output sample `out`: continues natively up to it, or drops anchors
    /// beyond it (ending on an interpolated one).
    fn stop_at(&mut self, out: u64) {
        let last = self.last();
        if out >= last.output_sample {
            self.native_to(out);
            return;
        }
        let keep = self
            .anchors
            .partition_point(|a| a.output_sample <= out)
            .max(1);
        let next = self.anchors[keep.min(self.anchors.len() - 1)];
        self.anchors.truncate(keep);
        let prev = self.last();
        if out > prev.output_sample && next.output_sample > prev.output_sample {
            let x = (out - prev.output_sample) as f64
                / (next.output_sample - prev.output_sample) as f64;
            self.anchors.push(WarpAnchor {
                output_sample: out,
                source_frame: prev.leaves_from() + x * (next.source_frame - prev.leaves_from()),
                jump_to: None,
            });
        }
    }

    /// Continues native playback up to output sample `out`.
    fn native_to(&mut self, out: u64) {
        let last = self.last();
        if out > last.output_sample {
            self.anchors.push(WarpAnchor {
                output_sample: out,
                source_frame: last.source_frame + (out - last.output_sample) as f64,
                jump_to: None,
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
                jump_to: None,
            });
        }
    }

    fn end_s(&self) -> f64 {
        self.last().output_sample as f64 / self.sr
    }

    fn build(self) -> Clip {
        let start = self.anchors[0].output_sample;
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
                gain: l.gain.build(start),
                eq_low: l.eq_low.build(start),
                hpf_hz: l.hpf.build(start),
                lpf_hz: l.lpf.build(start),
                filter_q: l.q.build(start),
                echo_send: l.send.build(start),
                echo_feedback: l.feedback.build(start),
                echo_delay_samples: l.delay.build(start),
                pitch_semitones: l.pitch.build(start),
                eq_mid: l.eq_mid.build(start),
                eq_high: l.eq_high.build(start),
                echo_hold: l.hold.build(start),
                echo_return: l.ret.build(start),
                reverb_send: l.reverb.build(start),
                varispeed: l.varispeed.build(start),
                stems: {
                    let lanes = dj_core::timeline::StemLanes {
                        drums: l.drums.build(start),
                        bass: l.bass.build(start),
                        vocals: l.vocals.build(start),
                        other: l.other.build(start),
                    };
                    (lanes.drums.is_some()
                        || lanes.bass.is_some()
                        || lanes.vocals.is_some()
                        || lanes.other.is_some())
                    .then_some(lanes)
                },
            },
            sources: self.sources,
        }
    }

    /// Adds an anchor at `out` playing source second `src_s`, jumping on to `jump_to_s` from
    /// it (a loop's wrap, ADR 0025) when given. The caller keeps the warp map valid.
    fn push(&mut self, out: u64, src_s: f64, jump_to_s: Option<f64>) {
        if out > self.last().output_sample {
            self.anchors.push(WarpAnchor {
                output_sample: out,
                source_frame: src_s * self.sr,
                jump_to: jump_to_s.map(|j| j * self.sr),
            });
        }
    }
}

/// Output sample (fractional) at which a clip playing natively from `last` reaches source
/// second `src_s`.
fn native_from(last: WarpAnchor, src_s: f64, sr: f64) -> f64 {
    last.output_sample as f64 + (src_s * sr - last.source_frame)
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
    let mut clips = vec![ClipB::new(0, &first, 0, plan.first_start_s, sr)];
    if plan.fade_in_s > 0.0 {
        let lanes = &mut clips[0].lanes;
        lanes.gain.at(0, 0.0, CurveShape::EqualPower);
        lanes
            .gain
            .at(smp(plan.fade_in_s, sr), 1.0, CurveShape::Hold);
    }
    let mut placed_transitions = Vec::with_capacity(plan.steps.len());
    // Clips transitions add (a tease, TX-08), appended after the play order's.
    let mut added: Vec<(usize, ClipB, ClipRole)> = Vec::new();
    // The riser before a big moment (TX-09), on the master bus.
    let (mut riser_level, mut riser_hz) = (LaneB::default(), LaneB::default());
    for (i, step) in plan.steps.iter().enumerate() {
        let spec = &step.transition;
        let (a, b) = (get(spec.outgoing)?, get(spec.incoming)?);
        let (a, b) = (a.as_ref(), b.as_ref());
        let deck = ((i + 1) % usize::from(decks)) as u8;
        // A tease takes the deck two along (TX-08): with four decks, the one whose song left
        // two transitions ago.
        let tease_deck = (decks >= 4).then_some(((i + 2) % usize::from(decks)) as u8);
        let a_clip = clips.last_mut().ok_or(PlanError::NoTracks)?;
        let (b_clip, placed, tease) = match spec.tempo {
            TempoPlan::Synced { .. } if spec.template == TemplateKind::LoopIn => {
                let (c, p) = loop_in(a_clip, a, b, spec, deck, cfg, sr)?;
                (c, p, None)
            }
            TempoPlan::Synced { beats_ratio, .. } => {
                synced(a_clip, a, b, spec, beats_ratio, (deck, tease_deck), cfg, sr)?
            }
            TempoPlan::Native => {
                let (c, p) = unsynced(a_clip, a, b, spec, deck, cfg, sr);
                (c, p, None)
            }
        };
        let (mut b_clip, mut placed, mut tease) = (b_clip, placed, tease);
        if let Some(cut) = step.cut_short {
            cut_short(a_clip, &mut b_clip, &mut placed, cut, sr);
            tease = tease.and_then(|t| cut_tease(t, cut, sr));
        }
        if let Some(t) = tease {
            added.push((i, t, ClipRole::Tease));
        }
        if spec.params.moment.is_some_and(|m| m.riser) {
            riser(
                (&mut riser_level, &mut riser_hz),
                a,
                placed.pivot_s,
                step.cut_short,
                cfg,
                sr,
            );
        }
        if step.cut_short.is_none() {
            let prediction = crate::predict::predict(a, b, spec, cfg);
            placed.predicted = prediction.as_ref().map(|p| (p.hole_lu, p.jump_db));
            placed.predicted_bass_clash_beats = prediction.map(|p| p.bass_clash_beats);
        }
        // The outgoing clip is the last one pushed; the incoming one is pushed next.
        placed.clips = vec![
            (clips.len() - 1, ClipRole::Outgoing),
            (clips.len(), ClipRole::Incoming),
        ];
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
    for (i, clip, role) in added {
        if let Some(t) = placed_transitions.get_mut(i) {
            t.clips.push((clips.len(), role));
            clips.push(clip);
        }
    }
    let mut timeline = Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: sr_hz,
        revision: 1,
        start_sample: 0,
        clips: clips.into_iter().map(ClipB::build).collect(),
        master: MasterLanes {
            riser_level: riser_level.build(0),
            riser_hz: riser_hz.build(0),
            ..MasterLanes::default()
        },
    };
    // Three or four decks at once: the master comes down by what they add up to (EN-04).
    let level = |id: TrackId, t: f64| {
        let track = planner.prepared(id)?;
        crate::lanes::short_term_lufs(&track.analysis()?.loudness, t)
    };
    crate::lanes::stage_gain(&mut timeline, &level, &cfg.staging);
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
    (deck, tease_deck): (u8, Option<u8>),
    cfg: &dj_core::config::PlannerConfig,
    sr: f64,
) -> Result<(ClipB, PlacedTransition, Option<ClipB>), PlanError> {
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
    // A tease of B's hook under A, before the ramp (TX-08), while A still plays natively.
    let tease = match (spec.template, tease_deck) {
        (TemplateKind::TeaseRecall, Some(t_deck)) => {
            let span = crate::templates::TeaseSpan::of(a, b, spec).ok_or_else(infeasible)?;
            Some(
                tease_clip(a_clip.last(), a, b, spec, &span, (a0, t_deck), cfg, sr)
                    .ok_or_else(infeasible)?,
            )
        }
        _ => None,
    };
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
    let stems = a.has_stems() && b.has_stems();
    let own_vocals = matches!(
        spec.template,
        TemplateKind::DoubleDrop
            | TemplateKind::VocalSafeBlend
            | TemplateKind::PartSwap
            | TemplateKind::DrumsBridge
            | TemplateKind::AcapellaBridge
            | TemplateKind::MashupPassage
    );
    if stems && !own_vocals {
        // Vocal handover: A's vocals are out by the midpoint, B's come in after it, so two
        // vocals never overlap.
        let mid = (len / 2.0).floor();
        a_clip.lanes.vocals.at(at(0.0), 1.0, CurveShape::EqualPower);
        a_clip.lanes.vocals.at(at(mid), 0.0, CurveShape::Hold);
        b_clip.lanes.vocals.at(at(0.0), 0.0, CurveShape::Hold);
        b_clip.lanes.vocals.at(at(mid), 0.0, CurveShape::EqualPower);
        b_clip.lanes.vocals.at(at(len), 1.0, CurveShape::Hold);
    }
    let a_src = |m: f64| a.beat_time(a0 as f64 + m);
    let b_src = |m: f64| b.beat_time(b0 as f64 + ratio * m);
    let levels = Levels {
        a: |m: f64| a_src(m).map_or(f64::NEG_INFINITY, |t| a.level_db(t)),
        b: |m: f64| b_src(m).map_or(f64::NEG_INFINITY, |t| b.level_db(t)),
        before: a_src(0.0).map_or(-14.0, |t| a.level_db(t - 1.5)),
        after: b_src(len).map_or(-14.0, |t| b.level_db(t + 3.0)),
        len,
    };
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
            synced_fade_out(a_clip, &levels, mid, len, |_| 1.0, &at);
            b_clip.lanes.gain.at(at(0.0), 0.0, CurveShape::EqualPower);
            b_clip.lanes.gain.at(at(mid), 1.0, CurveShape::Hold);
            b_clip.lanes.eq_low.at(at(0.0), 0.0, CurveShape::Hold);
            b_clip
                .lanes
                .eq_low
                .at(at(mid - 1.0), 0.0, CurveShape::Linear);
            b_clip.lanes.eq_low.at(at(mid), 1.0, CurveShape::Hold);
        }
        TemplateKind::PartSwap | TemplateKind::DrumsBridge | TemplateKind::AcapellaBridge => {
            let marks = crate::templates::vocal_marks(
                a,
                b,
                spec.template,
                &spec.params,
                (a0, b0, ratio),
                clock.length,
            )
            .unwrap_or_default();
            parts(a_clip, &mut b_clip, spec, a, marks, len, cfg, sr, &at);
        }
        TemplateKind::DoubleDrop => {
            // TX-09: B lands on its drop at full, A's drop goes on under it at
            // `double_drop_level` without its low end (one bass: B's); over the last bar A
            // fades out.
            let level = cfg.moments.double_drop_level;
            let bar = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1))).min(len);
            let edge = smp(ECHO_DRY_STOP_S, sr);
            let pivot = at(0.0);
            b_clip.lanes.gain.at(pivot, 1.0, CurveShape::Hold);
            a_clip
                .lanes
                .eq_low
                .at(pivot.saturating_sub(edge), 1.0, CurveShape::Linear);
            a_clip.lanes.eq_low.at(pivot, 0.0, CurveShape::Hold);
            a_clip
                .lanes
                .gain
                .at(pivot.saturating_sub(edge), 1.0, CurveShape::Linear);
            a_clip.lanes.gain.at(pivot, level, CurveShape::Hold);
            a_clip
                .lanes
                .gain
                .at(at(len - bar), level, CurveShape::EqualPower);
            a_clip.lanes.gain.at(at(len), 0.0, CurveShape::Hold);
        }
        TemplateKind::MashupPassage => {
            let marks = crate::templates::mashup_marks(a, b, &spec.params, (a0, b0, ratio))
                .ok_or_else(infeasible)?;
            if marks.len != clock.length {
                return Err(infeasible());
            }
            mashup_parts(a_clip, &mut b_clip, spec, a, marks, cfg, sr, &at);
        }
        _ => {
            // B rises to its blend level by the midpoint (a bar line), A fades from there.
            // The bass swaps at the first bar from the swap point (ADR 0033: a quarter, half or
            // three quarters of the overlap) where B's own material is loud enough to carry
            // the mix, else on the overlap's last beat (B's drop): A keeps its low end while B
            // is still in a quiet intro.
            let beats_per_bar = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1)));
            let mid = ((len / 2.0) / beats_per_bar).floor().max(1.0) * beats_per_bar;
            let target = |m: f64| levels.before + (levels.after - levels.before) * (m / len);
            let mut swap = len;
            let mut m = swap_from(spec, len, beats_per_bar);
            while m < len {
                if (levels.b)(m) >= target(m) - FILL_TOLERANCE_LU {
                    swap = m;
                    break;
                }
                m += beats_per_bar;
            }
            let swap_len = tr.bass_swap_beats.clamp(0.0, swap);
            let level = tr.blend_incoming_level;
            // B rises to its blend level, then to full over the swap: once it carries the low
            // end it carries the mix.
            b_clip.lanes.gain.at(at(0.0), 0.0, CurveShape::EqualPower);
            b_clip
                .lanes
                .gain
                .at(at(swap - swap_len), level, CurveShape::Linear);
            b_clip.lanes.gain.at(at(swap), 1.0, CurveShape::Hold);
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
            // Until the swap B's low end is cut: count it as carrying nothing (conservative,
            // so A stays up while B's lows are out).
            let incoming = |m: f64| if m >= swap { 1.0 } else { 0.0 };
            synced_fade_out(a_clip, &levels, mid, len, incoming, &at);
            let beat = 1.0f64.min(swap);
            match spec.template {
                TemplateKind::VocalSafeBlend => {
                    // B's drums first; its music at the swap (or with its vocal, if that is
                    // earlier); A's vocal out at the end of its line at the middle, B's on the
                    // next bar. Without stems, B's mid band (its vocal's) opens over the bar
                    // before its vocal is due, once A has no more to sing.
                    let marks = crate::templates::vocal_marks(
                        a,
                        b,
                        spec.template,
                        &spec.params,
                        (a0, b0, ratio),
                        clock.length,
                    )
                    .unwrap_or_default();
                    let v = marks.b_in.unwrap_or(mid).clamp(1.0, len);
                    if stems {
                        let music = swap.min(v - 1.0).max(beat);
                        b_clip.lanes.other.at(at(0.0), 0.0, CurveShape::Hold);
                        step(
                            &mut b_clip.lanes.other,
                            &at,
                            (music - beat, music),
                            (0.0, 1.0),
                        );
                        if let Some(e) = marks.a_out {
                            step(
                                &mut a_clip.lanes.vocals,
                                &at,
                                ((e - 0.25).max(0.0), e),
                                (1.0, 0.0),
                            );
                        }
                        b_clip.lanes.vocals.at(at(0.0), 0.0, CurveShape::Hold);
                        step(&mut b_clip.lanes.vocals, &at, (v - 1.0, v), (0.0, 1.0));
                    } else {
                        let bar = beats_per_bar;
                        b_clip.lanes.eq_mid.at(at(0.0), 0.0, CurveShape::Hold);
                        step(
                            &mut b_clip.lanes.eq_mid,
                            &at,
                            ((v - bar).max(0.0), v),
                            (0.0, 1.0),
                        );
                    }
                }
                TemplateKind::HalfDoubleTime => {
                    // One groove at a time: B's drums (its highs) out until the swap, where
                    // A's leave.
                    let (a_lane, b_lane) = if stems {
                        (&mut a_clip.lanes.drums, &mut b_clip.lanes.drums)
                    } else {
                        (&mut a_clip.lanes.eq_high, &mut b_clip.lanes.eq_high)
                    };
                    b_lane.at(at(0.0), 0.0, CurveShape::Hold);
                    step(b_lane, &at, (swap - beat, swap), (0.0, 1.0));
                    step(a_lane, &at, (swap - beat, swap), (1.0, 0.0));
                }
                _ => {}
            }
        }
    }
    // The transition starts changing what is heard with its tease, when it has one.
    let start_s = tease.as_ref().map_or(tau(-before) / sr, |t| {
        (t.anchors[0].output_sample as f64 / sr).min(tau(-before) / sr)
    });
    let placed = PlacedTransition {
        template: spec.template,
        from: spec.outgoing,
        to: spec.incoming,
        start_s,
        pivot_s: tau(0.0) / sr,
        outgoing_end_s: tau(len) / sr,
        end_s: tau(last_m) / sr,
        predicted: None,
        predicted_bass_clash_beats: None,
        declares: spec.declarations(),
        clips: Vec::new(),
    };
    Ok((b_clip, placed, tease))
}

/// The tease of a tease and recall (TX-08; the family's intent is on
/// [`TemplateKind::TeaseRecall`]): B's hook bars on a deck of their own, beat for beat under
/// A while A plays natively (`a_last` is A's clip's last anchor before the transition), A's
/// master beats counted from A's beat `a0`. Without its low end, and without B's vocal when
/// the spec says so; B's pitch shift applies as it will to B.
#[allow(clippy::too_many_arguments)]
fn tease_clip(
    a_last: WarpAnchor,
    a: &Prepared,
    b: &Prepared,
    spec: &TransitionSpec,
    span: &crate::templates::TeaseSpan,
    (a0, deck): (usize, u8),
    cfg: &dj_core::config::PlannerConfig,
    sr: f64,
) -> Option<ClipB> {
    let params = spec.params.tease?;
    let out = |m: f64| -> Option<u64> {
        let t = a.beat_time(a0 as f64 + m)?;
        Some(native_from(a_last, t, sr).round().max(0.0) as u64)
    };
    let mut clip = ClipB::new(
        deck,
        b,
        out(span.from)?,
        b.beat_time(span.b_beat(span.from))?,
        sr,
    );
    let beats = (span.to - span.from).round() as i64;
    for k in 1..=beats {
        let m = span.from + k as f64;
        clip.anchor(out(m)?, b.beat_time(span.b_beat(m))?);
    }
    let te = &cfg.tease;
    let fade = te.fade_beats.min((span.to - span.from) / 2.0);
    let lanes = &mut clip.lanes;
    lanes.gain.at(out(span.from)?, 0.0, CurveShape::EqualPower);
    lanes
        .gain
        .at(out(span.from + fade)?, te.level, CurveShape::Hold);
    lanes
        .gain
        .at(out(span.to - fade)?, te.level, CurveShape::EqualPower);
    lanes.gain.at(out(span.to)?, 0.0, CurveShape::Hold);
    lanes.eq_low.at(out(span.from)?, 0.0, CurveShape::Hold);
    if spec.pitch_shift_semitones != 0 {
        lanes.pitch.at(
            out(span.from)?,
            f32::from(spec.pitch_shift_semitones),
            CurveShape::Hold,
        );
    }
    if !params.vocal {
        clip.sources = Some(vec![Stem::Drums, Stem::Bass, Stem::Other]);
    }
    Some(clip)
}

/// A tease cut short by a skip (TX-08): gone if it had not begun, else it leaves over a
/// quarter of a second from where the skip takes effect.
fn cut_tease(mut tease: ClipB, cut: crate::sequence::CutShort, sr: f64) -> Option<ClipB> {
    let from = cut.from_sample;
    let (start, end) = (tease.anchors[0].output_sample, tease.last().output_sample);
    if from <= start {
        return None;
    }
    if from >= end {
        return Some(tease);
    }
    let to = (from + smp(0.25, sr)).min(end);
    let g = tease.lanes.gain.cut(from).unwrap_or(0.0);
    tease.lanes.gain.at(from, g, CurveShape::Linear);
    tease.lanes.gain.at(to, 0.0, CurveShape::Hold);
    tease.stop_at(to);
    Some(tease)
}

/// The loop's fader (TX-08): `planner.loop_in.level` for the whole bar; with B's stems the
/// loop is its drums alone, which come up to `stems_level`.
pub(crate) fn loop_level(b: &Prepared, cfg: &dj_core::config::PlannerConfig) -> f32 {
    if b.has_stems() {
        cfg.loop_in.stems_level
    } else {
        cfg.loop_in.level
    }
}

/// A loop-in (TX-08; its intent is on [`TemplateKind::LoopIn`]): B's entry bar loops under A
/// from the pivot (one jump per wrap, ADR 0025), then runs on into its second bar as A leaves
/// over the release. The release is a synced blend of its own: its clock starts at A's beat
/// after the loop and B's second bar, so the tempo ramp (if any) is the release's.
fn loop_in(
    a_clip: &mut ClipB,
    a: &Prepared,
    b: &Prepared,
    spec: &TransitionSpec,
    deck: u8,
    cfg: &dj_core::config::PlannerConfig,
    sr: f64,
) -> Result<(ClipB, PlacedTransition), PlanError> {
    let infeasible = || PlanError::Infeasible(spec.outgoing, spec.incoming);
    let span = crate::templates::LoopSpan::of(a, spec).ok_or_else(infeasible)?;
    let a0 = spec
        .outgoing_bar
        .and_then(|bar| a.downbeat_index(bar))
        .ok_or_else(infeasible)?;
    let b0 = spec
        .incoming_bar
        .and_then(|bar| b.downbeat_index(bar))
        .ok_or_else(infeasible)?;
    let (looped, release, bar) = (span.looped, span.release, span.bar);
    let a_rel = a0 + looped as usize;
    let clock = SyncClock::new(
        a,
        a_rel,
        b,
        b0 + bar as usize,
        1.0,
        release as u32,
        cfg.tempo.ramp_max_change_per_bar,
    )
    .ok_or_else(infeasible)?;
    let before = f64::from(clock.before);
    let after = f64::from(clock.after);
    let a_last = a_clip.last();
    let start_out = native_from(a_last, clock.a_ramp_start(a).ok_or_else(infeasible)?, sr);
    // Output sample of master beat m (from the loop's first downbeat): through the release's
    // clock from its ramp, A's native playback before it.
    let beat_a = |m: f64| a.beat_time(a0 as f64 + m);
    let tau = |m: f64| -> f64 {
        let r = m - looped;
        if r >= -before {
            start_out + clock.time_of(0.0, r) * sr
        } else {
            beat_a(m).map_or(start_out + (r + before) * 0.5 * sr, |t| {
                native_from(a_last, t, sr)
            })
        }
    };
    let at = |m: f64| tau(m).round().max(0.0) as u64;
    let first = (looped - before).min(0.0);
    // A: native up to the ramp, then one anchor per beat to the end of the release.
    a_clip.native_to(at(looped - before));
    for k in (-(clock.before as i64) + 1)..=(release as i64) {
        let src = beat_a(looped + k as f64).ok_or_else(infeasible)?;
        a_clip.anchor(at(looped + k as f64), src);
    }
    // B: its entry bar, wrapping at each bar line until the release, then on.
    let b_beat = |off: f64| b.beat_time(b0 as f64 + off);
    let mut b_clip = ClipB::new(deck, b, at(0.0), b_beat(0.0).ok_or_else(infeasible)?, sr);
    let last_m = looped + release + after;
    let beats = last_m.round() as i64;
    for j in 1..=beats {
        let m = j as f64;
        let wrap = m < looped - 1e-9 && (m / bar).fract().abs() < 1e-9;
        if wrap {
            b_clip.push(
                at(m),
                b_beat(bar).ok_or_else(infeasible)?,
                Some(b_beat(0.0).ok_or_else(infeasible)?),
            );
        } else {
            b_clip.push(
                at(m),
                b_beat(span.b_offset(m)).ok_or_else(infeasible)?,
                None,
            );
        }
    }
    if spec.pitch_shift_semitones != 0 {
        b_clip.lanes.pitch.at(
            at(0.0),
            f32::from(spec.pitch_shift_semitones),
            CurveShape::Hold,
        );
    }
    let tr = &cfg.transitions;
    // B rises over its first bar to the loop's level, without its low end (and with its stems,
    // only its drums); on the release its low end and its other parts come in over a beat.
    let rel = looped;
    let level = loop_level(b, cfg);
    {
        let l = &mut b_clip.lanes;
        l.gain.at(at(0.0), 0.0, CurveShape::EqualPower);
        l.gain.at(at(bar), level, CurveShape::Hold);
        step(&mut l.gain, &at, (rel - 1.0, rel), (level, 1.0));
        // B's low end (its bassline, its kick) waits for the release: A's is the only one.
        l.eq_low.at(at(0.0), 0.0, CurveShape::Hold);
        step(&mut l.eq_low, &at, (rel - 1.0, rel), (0.0, 1.0));
        if b.has_stems() {
            for stem in [Stem::Bass, Stem::Other, Stem::Vocals] {
                l.stem(stem).at(at(0.0), 0.0, CurveShape::Hold);
                step(l.stem(stem), &at, (rel - 1.0, rel), (0.0, 1.0));
            }
        }
    }
    // A: its low end leaves over the beat before the release, its high-pass rises and its
    // fader falls over the release (held up where B is too quiet to carry the mix).
    {
        let l = &mut a_clip.lanes;
        step(&mut l.eq_low, &at, (rel - 1.0, rel), (1.0, 0.0));
        l.hpf.at(at(rel), FILTER_OPEN_HZ, CurveShape::Exponential);
        l.hpf
            .at(at(rel + release), tr.quick_blend_hpf_hz, CurveShape::Hold);
    }
    let len = looped + release;
    let levels = Levels {
        a: |m: f64| beat_a(m).map_or(f64::NEG_INFINITY, |t| a.level_db(t)),
        b: |m: f64| b_beat(span.b_offset(m)).map_or(f64::NEG_INFINITY, |t| b.level_db(t)),
        before: beat_a(0.0).map_or(-14.0, |t| a.level_db(t - 1.5)),
        after: b_beat(span.b_offset(len)).map_or(-14.0, |t| b.level_db(t + 3.0)),
        len,
    };
    a_clip.lanes.gain.at(at(rel), 1.0, CurveShape::Linear);
    synced_fade_out(a_clip, &levels, rel, len, |_| 1.0, &at);
    let placed = PlacedTransition {
        template: spec.template,
        from: spec.outgoing,
        to: spec.incoming,
        start_s: tau(first) / sr,
        pivot_s: tau(0.0) / sr,
        outgoing_end_s: tau(len) / sr,
        end_s: tau(last_m) / sr,
        predicted: None,
        predicted_bass_clash_beats: None,
        declares: spec.declarations(),
        clips: Vec::new(),
    };
    Ok((b_clip, placed))
}

/// The techniques that trade parts (TX-06; their intent is on [`TemplateKind`]): a part swap,
/// a drums bridge and an acapella bridge, over `len` master beats from the pivot; the vocals
/// change hands at `marks`. The low end (kick and bass) changes hands within half a beat, the
/// music over a beat, so the bass lines and the keys meet for no longer than that.
#[allow(clippy::too_many_arguments)]
fn parts(
    a_clip: &mut ClipB,
    b_clip: &mut ClipB,
    spec: &TransitionSpec,
    a: &Prepared,
    marks: crate::templates::VocalMarks,
    len: f64,
    cfg: &dj_core::config::PlannerConfig,
    sr: f64,
    at: &impl Fn(f64) -> u64,
) {
    let h = crate::templates::Handover::of(a, spec.length_beats);
    let (bar, half) = (h.bar, h.half);
    const QUICK: f64 = 0.5;
    let (a_l, b_l) = (&mut a_clip.lanes, &mut b_clip.lanes);
    let a_out = marks.a_out.unwrap_or(half).clamp(0.25, len);
    let b_in = marks.b_in.unwrap_or(len).clamp(1.0, len);
    // B's vocal rises over the beat before `b_in`; A's fader closes over the last half beat.
    b_l.vocals.at(at(0.0), 0.0, CurveShape::Hold);
    step(&mut b_l.vocals, at, (b_in - 1.0, b_in), (0.0, 1.0));
    a_l.gain.at(at(len - QUICK), 1.0, CurveShape::Linear);
    a_l.gain.at(at(len), 0.0, CurveShape::Hold);
    // B's part `stem` comes in by master beat `m` over `over` beats.
    let b_in_by = |b_l: &mut Lanes, stem: Stem, m: f64, over: f64| {
        b_l.stem(stem).at(at(0.0), 0.0, CurveShape::Hold);
        step(b_l.stem(stem), at, (m - over, m), (0.0, 1.0));
    };
    match spec.template {
        TemplateKind::PartSwap => {
            // B's drums arrive over the first bar as A's leave, their low end cut until the
            // bass changes hands at the middle; the music changes hands three quarters in, or
            // a beat after A's vocal has finished its line.
            step(&mut a_l.vocals, at, (a_out - 0.25, a_out), (1.0, 0.0));
            let music = h.three_quarters.max(a_out + 1.0).min(len - 1.0);
            b_l.gain.at(at(0.0), 0.0, CurveShape::EqualPower);
            b_l.gain.at(at(bar), 1.0, CurveShape::Hold);
            step(&mut a_l.drums, at, (0.0, bar), (1.0, 0.0));
            b_l.eq_low.at(at(0.0), 0.0, CurveShape::Hold);
            step(&mut b_l.eq_low, at, (half - QUICK, half), (0.0, 1.0));
            b_in_by(b_l, Stem::Bass, half, QUICK);
            step(&mut a_l.bass, at, (half - QUICK, half), (1.0, 0.0));
            b_in_by(b_l, Stem::Other, music, 1.0);
            step(&mut a_l.other, at, (music - 1.0, music), (1.0, 0.0));
        }
        TemplateKind::DrumsBridge => {
            // A's bass, music and vocal leave as B's music and vocal arrive, at the middle;
            // A's drums carry the beat under them until the end, where B's drums and bass
            // take over (one low end at a time: A's kick, then B's).
            step(&mut a_l.vocals, at, (a_out - 0.25, a_out), (1.0, 0.0));
            step(&mut a_l.bass, at, (half - QUICK, half), (1.0, 0.0));
            step(&mut a_l.other, at, (half - 1.0, half), (1.0, 0.0));
            b_l.gain.at(at(0.0), 0.0, CurveShape::Hold);
            b_l.gain.at(at(half - 1.0), 0.0, CurveShape::EqualPower);
            b_l.gain.at(at(half), 1.0, CurveShape::Hold);
            b_in_by(b_l, Stem::Drums, len, QUICK);
            b_in_by(b_l, Stem::Bass, len, QUICK);
        }
        TemplateKind::AcapellaBridge => match spec.params.acapella {
            Some(AcapellaDirection::Incoming) => {
                // A is not singing; B's vocal arrives over A's music from the pivot; B's music
                // takes over at the middle.
                a_l.vocals.at(at(0.0), 0.0, CurveShape::Hold);
                b_l.gain.at(at(0.0), 0.0, CurveShape::EqualPower);
                b_l.gain.at(at(1.0), 1.0, CurveShape::Hold);
                for (stem, over) in [
                    (Stem::Drums, QUICK),
                    (Stem::Bass, QUICK),
                    (Stem::Other, 1.0),
                ] {
                    step(a_l.stem(stem), at, (half - over, half), (1.0, 0.0));
                    b_in_by(b_l, stem, half, over);
                }
            }
            _ => {
                // A's music leaves as B's arrives at the middle; A's vocal sings on to the end
                // of its line, into an echo that rings until B's vocal comes in at the end.
                for (stem, over) in [
                    (Stem::Drums, QUICK),
                    (Stem::Bass, QUICK),
                    (Stem::Other, 1.0),
                ] {
                    step(a_l.stem(stem), at, (half - over, half), (1.0, 0.0));
                }
                b_l.gain.at(at(0.0), 0.0, CurveShape::Hold);
                b_l.gain.at(at(half - 1.0), 0.0, CurveShape::EqualPower);
                b_l.gain.at(at(half), 1.0, CurveShape::Hold);
                let tr = &cfg.transitions;
                let period = a.beat_period().unwrap_or(0.5);
                let delay = (tr.echo_delay_beats * period * sr) as f32;
                a_l.delay
                    .at(at(a_out - 1.0), delay.max(1.0), CurveShape::Hold);
                a_l.feedback
                    .at(at(a_out - 1.0), tr.echo_feedback, CurveShape::Hold);
                a_l.send.at(at(a_out - 1.0), 0.0, CurveShape::Linear);
                a_l.send.at(at(a_out), tr.echo_send, CurveShape::Hold);
            }
        },
        _ => {}
    }
}

/// A mashup passage (TX-07; its intent is on [`TemplateKind::MashupPassage`]): one song's
/// vocal over the other's instrumental for the passage, the instrumentals handing over at
/// `marks.swap` (the low end within half a beat, the music over a beat), the vocals at
/// `marks.a_out` and `marks.b_in`.
#[allow(clippy::too_many_arguments)]
fn mashup_parts(
    a_clip: &mut ClipB,
    b_clip: &mut ClipB,
    spec: &TransitionSpec,
    a: &Prepared,
    marks: crate::templates::MashupMarks,
    cfg: &dj_core::config::PlannerConfig,
    sr: f64,
    at: &impl Fn(f64) -> u64,
) {
    const QUICK: f64 = 0.5;
    let len = f64::from(marks.len);
    let swap = marks.swap;
    let (a_l, b_l) = (&mut a_clip.lanes, &mut b_clip.lanes);
    // A's instrumental leaves at the swap; A's fader closes over the last half beat.
    for (stem, over) in [
        (Stem::Drums, QUICK),
        (Stem::Bass, QUICK),
        (Stem::Other, 1.0),
    ] {
        step(a_l.stem(stem), at, (swap - over, swap), (1.0, 0.0));
    }
    a_l.gain.at(at(len - QUICK), 1.0, CurveShape::Linear);
    a_l.gain.at(at(len), 0.0, CurveShape::Hold);
    match spec.params.acapella {
        Some(AcapellaDirection::Incoming) => {
            // A is between lines: its vocal stays out from the pivot; B's vocal alone comes in
            // over A's instrumental, and B's instrumental takes over at the end.
            a_l.vocals.at(at(0.0), 0.0, CurveShape::Hold);
            b_l.vocals.at(at(0.0), 1.0, CurveShape::Hold);
            b_l.gain.at(at(0.0), 0.0, CurveShape::EqualPower);
            b_l.gain.at(at(0.25), 1.0, CurveShape::Hold);
            for (stem, over) in [
                (Stem::Drums, QUICK),
                (Stem::Bass, QUICK),
                (Stem::Other, 1.0),
            ] {
                b_l.stem(stem).at(at(0.0), 0.0, CurveShape::Hold);
                step(b_l.stem(stem), at, (swap - over, swap), (0.0, 1.0));
            }
        }
        _ => {
            // B's drums and music rise over the passage's first bar, its bass and low end held
            // out until A's leave on the bar line; A's vocal sings on to the end of its line,
            // into an echo, and B's vocal comes in on the next bar line.
            b_l.gain.at(at(0.0), 0.0, CurveShape::EqualPower);
            b_l.gain.at(at(swap), 1.0, CurveShape::Hold);
            b_l.eq_low.at(at(0.0), 0.0, CurveShape::Hold);
            step(&mut b_l.eq_low, at, (swap - QUICK, swap), (0.0, 1.0));
            b_l.bass.at(at(0.0), 0.0, CurveShape::Hold);
            step(&mut b_l.bass, at, (swap - QUICK, swap), (0.0, 1.0));
            b_l.vocals.at(at(0.0), 0.0, CurveShape::Hold);
            step(
                &mut a_l.vocals,
                at,
                ((marks.a_out - 0.25).max(swap), marks.a_out),
                (1.0, 0.0),
            );
            step(
                &mut b_l.vocals,
                at,
                (marks.b_in - 1.0, marks.b_in),
                (0.0, 1.0),
            );
            let tr = &cfg.transitions;
            let period = a.beat_period().unwrap_or(0.5);
            let delay = (tr.echo_delay_beats * period * sr) as f32;
            let open = (marks.a_out - 1.0).max(swap);
            a_l.delay.at(at(open), delay.max(1.0), CurveShape::Hold);
            a_l.feedback
                .at(at(open), tr.echo_feedback, CurveShape::Hold);
            a_l.send.at(at(open), 0.0, CurveShape::Linear);
            a_l.send.at(at(marks.a_out), tr.echo_send, CurveShape::Hold);
        }
    }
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
    let pivot = a_clip.out_at(spec.outgoing_s);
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
            let echo = echo_of(spec, a, cfg);
            let delay = (echo.delay_beats * period * sr) as f32;
            let tail_end = pivot_s + echo.tail_s;
            let lanes = &mut a_clip.lanes;
            lanes
                .delay
                .at(at(build_start), delay.max(1.0), CurveShape::Hold);
            lanes
                .feedback
                .at(at(build_start), echo.feedback, CurveShape::Hold);
            if let Some(e) = spec.params.echo {
                // The tail rings its bars, then its feedback closes over the last beat.
                lanes.feedback.at(
                    at((tail_end - period).max(pivot_s)),
                    e.feedback,
                    CurveShape::Linear,
                );
                lanes.feedback.at(at(tail_end), 0.0, CurveShape::Hold);
            }
            lanes.send.at(at(build_start), 0.0, CurveShape::Linear);
            lanes.send.at(at(pivot_s), tr.echo_send, CurveShape::Hold);
            if spec.params.echo.is_some_and(|e| e.vocal_only) && a.has_stems() {
                // Only the vocal is echoed out (TX-06): A's instrumental leaves over the build
                // as the send opens, so the echo is fed its last line and little else, and only
                // the vocal rings in the tail. On A's own deck: the vocal needs no deck of its
                // own when the instrumental leaves with the build.
                for stem in [Stem::Drums, Stem::Bass, Stem::Other] {
                    let lane = lanes.stem(stem);
                    lane.at(at(build_start), 1.0, CurveShape::EqualPower);
                    lane.at(at(pivot_s - ECHO_DRY_STOP_S), 0.0, CurveShape::Hold);
                }
            }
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
                pivot_s + echo.tail_s,
            )
        }
        TemplateKind::EchoHold => {
            // TX-09 (its intent is on the family): A's low end leaves over the beat before the
            // filled bar; over that bar A fills the echo (one bar of delay, no feedback); then
            // A's dry signal stops and the echo holds the bar until the pivot, where it is cut
            // and B lands.
            let period = a.beat_period().unwrap_or(0.5);
            let bar_s = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1))) * period;
            let hold_start = pivot_s - len_s;
            let fill = hold_start - bar_s;
            let eq_from = fill - period;
            let lanes = &mut a_clip.lanes;
            lanes
                .delay
                .at(at(eq_from), (bar_s * sr) as f32, CurveShape::Hold);
            lanes.feedback.at(at(eq_from), 0.0, CurveShape::Hold);
            lanes
                .send
                .at(at(fill).saturating_sub(1), 0.0, CurveShape::Linear);
            lanes.send.at(at(fill), 1.0, CurveShape::Hold);
            lanes
                .hold
                .at(at(hold_start).saturating_sub(1), 0.0, CurveShape::Linear);
            lanes.hold.at(at(hold_start), 1.0, CurveShape::Hold);
            lanes.hold.at(at(pivot_s), 0.0, CurveShape::Hold);
            lanes
                .ret
                .at(at(pivot_s - ECHO_DRY_STOP_S), 1.0, CurveShape::Linear);
            lanes.ret.at(at(pivot_s), 0.0, CurveShape::Hold);
            lanes.eq_low.at(at(eq_from), 1.0, CurveShape::Linear);
            lanes.eq_low.at(at(fill), 0.0, CurveShape::Hold);
            lanes
                .gain
                .at(at(hold_start - ECHO_DRY_STOP_S), 1.0, CurveShape::Linear);
            lanes.gain.at(at(hold_start), 0.0, CurveShape::Hold);
            land(&mut b_clip, pivot_s, ECHO_DRY_STOP_S, sr);
            // A's clip ends with its dry signal; the held echo plays on to the pivot.
            (eq_from, hold_start + ECHO_DRY_STOP_S, pivot_s)
        }
        TemplateKind::ReverbWash => {
            // TX-09: A's reverb send rises over the wash while its fader eases down; on the
            // pivot the fader closes and the reverb's tail rings on under B.
            let mo = &cfg.moments;
            let wash = pivot_s - len_s;
            let lanes = &mut a_clip.lanes;
            lanes.reverb.at(at(wash), 0.0, CurveShape::Linear);
            lanes.reverb.at(
                at(pivot_s - ECHO_DRY_STOP_S),
                mo.wash_send,
                CurveShape::Hold,
            );
            lanes.gain.at(at(wash), 1.0, CurveShape::Linear);
            lanes.gain.at(
                at(pivot_s - ECHO_DRY_STOP_S),
                mo.wash_dry,
                CurveShape::Linear,
            );
            lanes.gain.at(at(pivot_s), 0.0, CurveShape::Hold);
            land(&mut b_clip, pivot_s, ECHO_DRY_STOP_S, sr);
            (wash, pivot_s, pivot_s + a.reverb_decay_s())
        }
        TemplateKind::RollDrop => {
            // TX-09: from the roll's first downbeat A's playback jumps back after each loop,
            // the loops halving, under a rising high-pass; a silent last beat when asked.
            let m = spec.params.moment.unwrap_or_default();
            let roll = roll_loops(m.beats);
            let beats: f64 = roll.iter().sum();
            let l_src = a
                .beat_index_at(spec.outgoing_s)
                .and_then(|j| a.beat_time(j.round() - beats))
                .unwrap_or(spec.outgoing_s - len_s);
            let p_local = (spec.outgoing_s - l_src) / beats.max(1.0);
            let start = a_clip.out_at(l_src) / sr;
            a_clip.native_to(at(start));
            let mut t = start;
            for (k, seg) in roll.iter().enumerate() {
                t += seg * p_local;
                let last = k + 1 == roll.len();
                a_clip.push(at(t), l_src + seg * p_local, (!last).then_some(l_src));
            }
            let lanes = &mut a_clip.lanes;
            lanes
                .hpf
                .at(at(start), FILTER_OPEN_HZ, CurveShape::Exponential);
            lanes
                .hpf
                .at(at(pivot_s), cfg.moments.roll_highpass_hz, CurveShape::Hold);
            let silent_from = pivot_s - f64::from(m.gap_beats) * p_local;
            lanes
                .gain
                .at(at(silent_from - ECHO_DRY_STOP_S), 1.0, CurveShape::Linear);
            lanes.gain.at(at(silent_from), 0.0, CurveShape::Hold);
            land(&mut b_clip, pivot_s, ECHO_DRY_STOP_S, sr);
            (start, pivot_s, pivot_s)
        }
        TemplateKind::Reset => {
            // TX-09: a brake (the rate falls to 0 over the reset's beats) or a spin-back (the
            // rate is pulled to `spin_back_rate` over a quarter beat while the fader closes);
            // A's clip ends on the pivot, where B lands.
            let m = spec.params.moment.unwrap_or_default();
            let period = a.beat_period().unwrap_or(0.5);
            let from = pivot_s - len_s;
            let lanes = &mut a_clip.lanes;
            lanes.varispeed.at(at(from), 1.0, CurveShape::Linear);
            if m.spin_back {
                let pulled = from + period / 4.0;
                lanes
                    .varispeed
                    .at(at(pulled), cfg.moments.spin_back_rate, CurveShape::Hold);
                lanes.gain.at(at(pulled), 1.0, CurveShape::EqualPower);
                lanes.gain.at(at(pivot_s), 0.0, CurveShape::Hold);
            } else {
                lanes.varispeed.at(at(pivot_s), 0.0, CurveShape::Hold);
                lanes
                    .gain
                    .at(at(pivot_s - ECHO_DRY_STOP_S), 1.0, CurveShape::Linear);
                lanes.gain.at(at(pivot_s), 0.0, CurveShape::Hold);
            }
            land(&mut b_clip, pivot_s, ECHO_DRY_STOP_S, sr);
            (from, pivot_s, pivot_s)
        }
        TemplateKind::CutOnOne | TemplateKind::DropSwap => {
            // A stops `cut_gap_beats` before B lands (ADR 0033); B lands on the pivot. A drop
            // swap (TX-09) is a cut without a gap from A's drop downbeat onto B's.
            let xf = len_s.max(1.0 / sr);
            let stop =
                pivot_s - f64::from(spec.params.cut_gap_beats) * a.beat_period().unwrap_or(0.5);
            a_clip
                .lanes
                .gain
                .at(at(stop - xf), 1.0, CurveShape::EqualPower);
            a_clip.lanes.gain.at(at(stop), 0.0, CurveShape::Hold);
            b_clip
                .lanes
                .gain
                .at(at(pivot_s - xf), 0.0, CurveShape::EqualPower);
            b_clip.lanes.gain.at(at(pivot_s), 1.0, CurveShape::Hold);
            (stop - xf, stop, pivot_s)
        }
        TemplateKind::FilterFade => {
            let end = pivot_s + len_s;
            let mid = pivot_s + len_s / 2.0;
            let filter = filter_of(spec, b);
            if matches!(filter.swept, FilterSweep::Outgoing) {
                // A's low-pass closes over the whole fade.
                a_clip
                    .lanes
                    .lpf
                    .at(at(pivot_s), LPF_OPEN_HZ, CurveShape::Exponential);
                a_clip
                    .lanes
                    .lpf
                    .at(at(end), tr.filter_closed_hz, CurveShape::Hold);
            }
            if matches!(filter.swept, FilterSweep::Incoming | FilterSweep::Both) {
                // B arrives through an opening high-pass.
                b_clip
                    .lanes
                    .hpf
                    .at(at(pivot_s), tr.quick_blend_hpf_hz, CurveShape::Exponential);
                b_clip
                    .lanes
                    .hpf
                    .at(at(end), FILTER_OPEN_HZ, CurveShape::Hold);
            }
            if matches!(filter.swept, FilterSweep::Both) {
                // ... while A's low-pass closes over the second half.
                a_clip
                    .lanes
                    .lpf
                    .at(at(mid), LPF_OPEN_HZ, CurveShape::Exponential);
                a_clip
                    .lanes
                    .lpf
                    .at(at(end), tr.filter_closed_hz, CurveShape::Hold);
            }
            if spec.params.filter.is_some() {
                // The swept filters' resonance (no lane: no peak, as before TX-02).
                let q = filter.resonance;
                if !matches!(filter.swept, FilterSweep::Incoming) {
                    a_clip.lanes.q.at(at(pivot_s), q, CurveShape::Hold);
                }
                if !matches!(filter.swept, FilterSweep::Outgoing) {
                    b_clip.lanes.q.at(at(pivot_s), q, CurveShape::Hold);
                    b_clip.lanes.q.at(at(end), DEFAULT_Q, CurveShape::Hold);
                }
            }
            b_clip
                .lanes
                .gain
                .at(at(pivot_s), 0.0, CurveShape::EqualPower);
            b_clip.lanes.gain.at(at(mid), 1.0, CurveShape::Hold);
            // One bassline at a time: A's low end hands over to B's at the midpoint (a
            // low-pass keeps A's bass, so the filter alone would leave both).
            let swap = (tr.bass_swap_beats * a.beat_period().unwrap_or(0.5)).min(len_s / 4.0);
            b_clip.lanes.eq_low.at(at(pivot_s), 0.0, CurveShape::Hold);
            b_clip
                .lanes
                .eq_low
                .at(at(mid - swap), 0.0, CurveShape::Linear);
            b_clip.lanes.eq_low.at(at(mid), 1.0, CurveShape::Hold);
            a_clip
                .lanes
                .eq_low
                .at(at(mid - swap), 1.0, CurveShape::Linear);
            a_clip.lanes.eq_low.at(at(mid), 0.0, CurveShape::Hold);
            unsynced_fade_out(a_clip, a, b, spec, pivot_s, mid, end, |_| 1.0, sr);
            (pivot_s, end, end)
        }
        _ => {
            let end = pivot_s + len_s;
            b_clip
                .lanes
                .gain
                .at(at(pivot_s), 0.0, CurveShape::EqualPower);
            b_clip.lanes.gain.at(at(end), 1.0, CurveShape::Hold);
            let incoming = |x: f64| (std::f64::consts::FRAC_PI_2 * x).sin();
            unsynced_fade_out(a_clip, a, b, spec, pivot_s, pivot_s, end, incoming, sr);
            (pivot_s, end, end)
        }
    };
    a_clip.stop_at(at(a_stop_s));
    let placed = PlacedTransition {
        template: spec.template,
        from: spec.outgoing,
        to: spec.incoming,
        start_s,
        pivot_s,
        outgoing_end_s: a_stop_s,
        end_s,
        predicted: None,
        predicted_bass_clash_beats: None,
        declares: spec.declarations(),
        clips: Vec::new(),
    };
    (b_clip, placed)
}

/// Filter Q without a peak (Butterworth).
pub(crate) const DEFAULT_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The riser before a moment landing at `pivot_s` (TX-09): band-passed noise on the master
/// bus swelling over `planner.moments.riser_beats` of A to `riser_under_db` under A's body
/// while its band climbs, stopping on the one. A skip that cuts the transition short fades it
/// over the cut.
fn riser(
    (level, hz): (&mut LaneB, &mut LaneB),
    a: &Prepared,
    pivot_s: f64,
    cut: Option<crate::sequence::CutShort>,
    cfg: &dj_core::config::PlannerConfig,
    sr: f64,
) {
    let mo = &cfg.moments;
    let period = a.beat_period().unwrap_or(0.5);
    let start = (pivot_s - f64::from(mo.riser_beats) * period).max(0.0);
    let body = a
        .scorecard_body_db()
        .or_else(|| a.body_db())
        .unwrap_or(-14.0);
    let top = 10f64.powf((body - mo.riser_under_db) / 20.0) as f32;
    level.at(smp(start, sr), 0.0, CurveShape::Linear);
    level.at(smp(pivot_s - ECHO_DRY_STOP_S, sr), top, CurveShape::Linear);
    level.at(smp(pivot_s, sr), 0.0, CurveShape::Hold);
    hz.at(smp(start, sr), mo.riser_from_hz, CurveShape::Exponential);
    hz.at(smp(pivot_s, sr), mo.riser_to_hz, CurveShape::Hold);
    if let Some(c) = cut {
        let to = c.from_sample + smp(c.over_s, sr).max(1);
        if let Some(v) = level.cut(c.from_sample) {
            level.at(c.from_sample, v, CurveShape::Linear);
            level.at(to, 0.0, CurveShape::Hold);
        }
    }
}

/// B lands on the pivot: its fader opens over the `over_s` before it (TX-09's moments).
fn land(b_clip: &mut ClipB, pivot_s: f64, over_s: f64, sr: f64) {
    b_clip
        .lanes
        .gain
        .at(smp(pivot_s - over_s, sr), 0.0, CurveShape::EqualPower);
    b_clip
        .lanes
        .gain
        .at(smp(pivot_s, sr), 1.0, CurveShape::Hold);
}

/// A roll's loops, in beats, in the order they play (TX-09): over 8 beats a bar, then 2, 1, ½
/// and ½; over 4 beats 2, 1, ½ and ½. Each loop starts on the roll's first downbeat.
pub(crate) fn roll_loops(beats: u32) -> Vec<f64> {
    if beats >= 8 {
        vec![4.0, 2.0, 1.0, 0.5, 0.5]
    } else {
        vec![2.0, 1.0, 0.5, 0.5]
    }
}

/// Master beat from which a blend looks for its bass swap (ADR 0033): its swap point's share
/// of the overlap, down to a bar line, at least one bar (the middle when the spec names none).
pub(crate) fn swap_from(spec: &TransitionSpec, len: f64, beats_per_bar: f64) -> f64 {
    let fraction = spec.params.bass_swap.map_or(0.5, |s| s.fraction());
    ((len * fraction) / beats_per_bar).floor().max(1.0) * beats_per_bar
}

/// An echo-out's echo as played.
pub(crate) struct EchoPlayed {
    /// Delay, beats of A.
    pub(crate) delay_beats: f64,
    /// Feedback.
    pub(crate) feedback: f32,
    /// Seconds the echo rings after the pivot.
    pub(crate) tail_s: f64,
}

/// The echo `spec` plays: its parameters, or the fixed echo of before TX-02.
pub(crate) fn echo_of(
    spec: &TransitionSpec,
    a: &Prepared,
    cfg: &dj_core::config::PlannerConfig,
) -> EchoPlayed {
    let tr = &cfg.transitions;
    match spec.params.echo {
        Some(e) => {
            let period = a.beat_period().unwrap_or(0.5);
            let bpb = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1)));
            EchoPlayed {
                delay_beats: e.delay_beats,
                feedback: e.feedback,
                tail_s: f64::from(e.tail_bars) * bpb * period,
            }
        }
        None => EchoPlayed {
            delay_beats: tr.echo_delay_beats,
            feedback: tr.echo_feedback,
            tail_s: tr.echo_tail_s,
        },
    }
}

/// The filter `spec` plays: its parameters, or the fixed rule of before TX-02 (A's low-pass
/// into a beatless intro, both songs swept otherwise, no peak).
pub(crate) fn filter_of(spec: &TransitionSpec, b: &Prepared) -> FilterParams {
    spec.params.filter.unwrap_or(FilterParams {
        swept: if b.beatless_until(spec.incoming_s).is_some() {
            FilterSweep::Outgoing
        } else {
            FilterSweep::Both
        },
        resonance: DEFAULT_Q,
    })
}

/// Predicted levels around a synced overlap, in LUFS, by master beat.
struct Levels<FA: Fn(f64) -> f64, FB: Fn(f64) -> f64> {
    a: FA,
    b: FB,
    /// A alone, just before the overlap.
    before: f64,
    /// B alone, just after it.
    after: f64,
    len: f64,
}

/// Fader level for the outgoing track that keeps the predicted mix no more than
/// [`FILL_TOLERANCE_LU`] below `target_db`, given the incoming track at fader `gb`.
pub(crate) fn fill_gain(a_db: f64, b_db: f64, gb: f64, target_db: f64) -> f64 {
    let power = |db: f64| 10f64.powf(db / 10.0);
    let need = power(target_db - FILL_TOLERANCE_LU) - gb * gb * power(b_db);
    if need <= 0.0 || !a_db.is_finite() {
        0.0
    } else {
        (need / power(a_db)).sqrt().min(1.0)
    }
}

/// A's fade-out over master beats `from..len`, one point per beat: an equal-power fall, held
/// up where B is still too quiet to carry the mix (a quiet intro), always reaching zero on beat
/// `len`. `incoming(m)` is B's fader at master beat `m`.
fn synced_fade_out<FA, FB, FI, FT>(
    a_clip: &mut ClipB,
    levels: &Levels<FA, FB>,
    from: f64,
    len: f64,
    incoming: FI,
    at: &FT,
) where
    FA: Fn(f64) -> f64,
    FB: Fn(f64) -> f64,
    FI: Fn(f64) -> f64,
    FT: Fn(f64) -> u64,
{
    let span = (len - from).max(1.0);
    let mut m = from;
    while m < len {
        let x = (m - from) / span;
        let target = levels.before + (levels.after - levels.before) * (m / levels.len.max(1.0));
        let template = (std::f64::consts::FRAC_PI_2 * x).cos();
        let fill = fill_gain((levels.a)(m), (levels.b)(m), incoming(m), target);
        a_clip
            .lanes
            .gain
            .at(at(m), template.max(fill) as f32, CurveShape::Linear);
        m += 1.0;
    }
    a_clip.lanes.gain.at(at(len), 0.0, CurveShape::Hold);
}

/// Unsynced version of [`synced_fade_out`]: points every [`FADE_STEP_S`] from `from_s` to
/// `end_s` (output seconds), both tracks at native speed from the pivot.
#[allow(clippy::too_many_arguments)]
fn unsynced_fade_out(
    a_clip: &mut ClipB,
    a: &Prepared,
    b: &Prepared,
    spec: &TransitionSpec,
    pivot_s: f64,
    from_s: f64,
    end_s: f64,
    incoming: impl Fn(f64) -> f64,
    sr: f64,
) {
    let a_src = |t: f64| spec.outgoing_s + (t - pivot_s);
    let b_src = |t: f64| spec.incoming_s + (t - pivot_s);
    let before = a.level_db(spec.outgoing_s - 1.5);
    let after = b.level_db(b_src(end_s) + 3.0);
    let span = (end_s - from_s).max(1e-3);
    let whole = (end_s - pivot_s).max(1e-3);
    let mut t = from_s;
    while t < end_s - 1e-9 {
        let x = (t - from_s) / span;
        let target = before + (after - before) * ((t - pivot_s) / whole);
        let template = (std::f64::consts::FRAC_PI_2 * x).cos();
        let gb = incoming((t - pivot_s) / whole);
        let fill = fill_gain(a.level_db(a_src(t)), b.level_db(b_src(t)), gb, target);
        a_clip
            .lanes
            .gain
            .at(smp(t, sr), template.max(fill) as f32, CurveShape::Linear);
        t += FADE_STEP_S;
    }
    a_clip.lanes.gain.at(smp(end_s, sr), 0.0, CurveShape::Hold);
}

/// Shortens a running transition (`skip` during a transition): from `cut.from_sample`, A fades
/// from wherever it is to silence over `cut.over_s` and stops (a held echo's return with it);
/// B's fader, low band and filters return to neutral over the same time. Tempo is untouched,
/// so beats stay aligned. A holds its level until B sounds (TX-12): when B enters after the
/// skip (a tempo ramp's lead-in, a tease's gap before the real entry), a fade begun at the
/// skip left A near silence for as long as B took to come in (a skip in a tease: a 38 s fade,
/// a hole of 24 LU).
fn cut_short(
    a_clip: &mut ClipB,
    b_clip: &mut ClipB,
    placed: &mut PlacedTransition,
    cut: crate::sequence::CutShort,
    sr: f64,
) {
    let from = cut.from_sample;
    let to = from + smp(cut.over_s, sr).max(1);
    let b_enters = b_clip.anchors.first().map_or(from, |a| a.output_sample);
    let fade_from = b_enters.clamp(from, to - 1);
    let a = &mut a_clip.lanes;
    let ga = a.gain.cut(from).unwrap_or(1.0);
    if fade_from > from {
        a.gain.at(from, ga, CurveShape::Hold);
    }
    a.gain.at(fade_from, ga, CurveShape::Linear);
    a.gain.at(to, 0.0, CurveShape::Hold);
    for lane in [
        &mut a.eq_low,
        &mut a.hpf,
        &mut a.lpf,
        &mut a.send,
        &mut a.feedback,
        &mut a.delay,
        &mut a.reverb,
        &mut a.varispeed,
    ] {
        if let Some(v) = lane.cut(from) {
            lane.at(from, v, CurveShape::Hold);
        }
    }
    // A held echo (TX-09) fades with A and lets go.
    for lane in [&mut a.ret, &mut a.hold] {
        if let Some(v) = lane.cut(from) {
            if fade_from > from {
                lane.at(from, v, CurveShape::Hold);
            }
            lane.at(fade_from, v, CurveShape::Linear);
            lane.at(to, 0.0, CurveShape::Hold);
        }
    }
    a_clip.stop_at(to);
    let b = &mut b_clip.lanes;
    for (lane, neutral, shape) in [
        (&mut b.gain, 1.0, CurveShape::Linear),
        (&mut b.eq_low, 1.0, CurveShape::Linear),
        (&mut b.hpf, FILTER_OPEN_HZ, CurveShape::Exponential),
        (&mut b.lpf, LPF_OPEN_HZ, CurveShape::Exponential),
    ] {
        if let Some(v) = lane.cut(from) {
            lane.at(from, v, shape);
            lane.at(to, neutral, CurveShape::Hold);
        }
    }
    let to_s = to as f64 / sr;
    placed.outgoing_end_s = placed.outgoing_end_s.min(to_s);
    placed.end_s = placed.end_s.max(to_s);
}
