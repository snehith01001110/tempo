//! One deck: follows a clip's warp map and applies its automation.

use std::sync::Arc;
use std::time::Instant;

use dj_core::config::EngineConfig;
use dj_core::ids::TrackId;
use dj_core::stems::Stem;
use dj_core::timeline::{AutomationLane, Clip, LaneParam, WarpMap};
use dj_dsp::{Echo, EchoParams, Isolator, SignalsmithStretcher, Smoother, Svf, TimeStretcher};

use crate::lanes::fill;
use crate::media::{StemBuffers, TrackBuffer};

/// Fade applied where a warp span starts or ends, so a clip can never start or stop with a
/// click even if its automation forgot to fade.
const EDGE_FADE_MS: f64 = 2.0;
/// The stretcher is engaged this long before it is needed, in 256-sample steps checked ahead.
const PREENGAGE_MS: f64 = 200.0;
const PREENGAGE_STEP: u64 = 256;
/// A playback ratio this close to 1 needs no stretcher.
const RATIO_EPSILON: f64 = dj_core::timeline::NATIVE_RATIO_TOLERANCE;
/// A pitch shift this small (semitones) needs no stretcher.
const PITCH_EPSILON: f32 = dj_core::timeline::NATIVE_PITCH_TOLERANCE;
/// Fader gain below which a deck is treated as silent (-80 dB): only then may it leave the
/// stretcher.
const SILENT_GAIN: f32 = 1e-4;

/// Smoothed parameters, in lane order.
const P_GAIN: usize = 0;
const P_LOW: usize = 1;
const P_MID: usize = 2;
const P_HIGH: usize = 3;
const P_HPF: usize = 4;
const P_LPF: usize = 5;
const P_Q: usize = 6;
const P_SEND: usize = 7;
const P_FEEDBACK: usize = 8;
const P_DELAY: usize = 9;
const P_PITCH: usize = 10;
/// Stem gains, in `Stem::ALL` order.
const P_STEMS: usize = 11;
/// The effects of ADR 0025 (EN-03): smoothed only while their lane is present.
const P_HOLD: usize = 15;
const P_RETURN: usize = 16;
const P_REVERB: usize = 17;
const PARAMS: usize = 18;
/// A varispeed tail's position is checkpointed this often, in output samples, so a deck that
/// starts inside a tail (a seek, a restarted clip) finds its position in a bounded number of
/// steps and gets exactly the value a deck playing through would have.
const VARISPEED_STEP: u64 = 1_024;
/// Above this rate (either way) a varispeed read averages the source frames it passes over, a
/// box filter against the worst of the aliasing.
const VARISPEED_MAX_TAPS: usize = 4;

/// A clip resolved against loaded media, with the interval it owns its deck.
#[derive(Clone, Debug)]
pub(crate) struct ResolvedClip {
    pub(crate) index: usize,
    pub(crate) track_id: TrackId,
    pub(crate) track: Arc<TrackBuffer>,
    pub(crate) stems: Option<Arc<StemBuffers>>,
    pub(crate) owned_from: u64,
    pub(crate) owned_to: u64,
    /// The clip's jumps, worked out off the real-time thread (ADR 0025).
    pub(crate) jumps: Vec<Jump>,
    /// The clip's varispeed tail, if it has one, worked out off the real-time thread.
    pub(crate) varispeed: Option<VarispeedPlan>,
}

/// Where a varispeed tail starts and its played position every [`VARISPEED_STEP`] samples:
/// the position at `start + k · STEP` is `checkpoints[k]`; from one sample to the next it
/// moves by the lane's rate at the first. Worked out by `prepare`, off the real-time thread.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VarispeedPlan {
    start: u64,
    checkpoints: Vec<f64>,
}

/// The varispeed plan of `clip` (validated: the lane starts inside the span, after every jump,
/// and its tail is bounded).
pub(crate) fn varispeed_plan(clip: &Clip, jumps: &[Jump]) -> Option<VarispeedPlan> {
    let lane = clip.lanes.varispeed.as_ref()?;
    let start = lane.points.first()?.at;
    let (_, end) = clip.warp.span()?;
    let mut pos = played_at(&clip.warp, jumps, start)?;
    let mut checkpoints = Vec::with_capacity(((end - start) / VARISPEED_STEP + 2) as usize);
    let mut rate = vec![0.0f32; VARISPEED_STEP as usize];
    let mut t = start;
    while t <= end {
        checkpoints.push(pos);
        fill(Some(lane), 1.0, t, &mut rate);
        for r in &rate {
            pos += f64::from(*r);
        }
        t += VARISPEED_STEP;
    }
    Some(VarispeedPlan { start, checkpoints })
}

/// A jump of a clip's warp map in the deck's continuous ("played") source coordinate: frames
/// played since the clip's first anchor, counted through jumps, plus that anchor's source
/// frame. The stretcher and the bypass path both follow this coordinate, so a jump is never a
/// discontinuity for them; only the reader below turns it into source frames, crossfading
/// from the old position to the new one just before the jump.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Jump {
    /// Output sample of the jump anchor.
    out: u64,
    /// Played position at the jump.
    at: f64,
    /// Played minus source position before the jump.
    before: f64,
    /// Played minus source position after the jump.
    after: f64,
    /// Crossfade length, in played frames, ending at `at`.
    xfade: f64,
}

/// The jumps of `warp` with crossfades of `xfade` source frames, each shortened if needed so it
/// never reaches back past the previous jump (validation keeps them apart; this only degrades).
pub(crate) fn jump_table(warp: &WarpMap, xfade: f64) -> Vec<Jump> {
    let mut out = Vec::new();
    let Some(first) = warp.anchors.first() else {
        return out;
    };
    let (mut offset, mut since) = (0.0, first.source_frame);
    for a in warp.jumps() {
        let to = a.leaves_from();
        let at = a.source_frame + offset;
        let after = at - to;
        out.push(Jump {
            out: a.output_sample,
            at,
            before: offset,
            after,
            xfade: xfade.min(at - since).max(0.0),
        });
        offset = after;
        since = at;
    }
    out
}

pub(crate) struct Deck {
    sample_rate: f64,
    stretcher: SignalsmithStretcher,
    latency_in: f64,
    latency_out: f64,
    preroll: usize,
    xfade_step: f32,
    edge_fade: f64,
    preengage_steps: usize,
    settle: u64,
    max_drift: f64,
    warm_at: u64,
    resyncs: u64,
    // State.
    active: Option<(TrackId, u64)>,
    engaged: bool,
    xfade: f32,
    cursor: i64,
    /// Varispeed: the played position for output sample `vs_next`.
    vs_pos: f64,
    vs_next: u64,
    vs_fade_below: f32,
    isolator: Isolator,
    hpf: Svf,
    lpf: Svf,
    echo: Echo,
    smoothers: [Smoother; PARAMS],
    // Block scratch.
    params: [Vec<f32>; PARAMS],
    rate: Vec<f32>,
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    st_l: Vec<f32>,
    st_r: Vec<f32>,
    st_in: Vec<f32>,
    st_out: Vec<f32>,
    preroll_buf: Vec<f32>,
    /// Where in the stretcher's step interval this deck's steps fall, output frames.
    stagger: u64,
    /// Where this block's time went (diagnostics; reset by the engine every block).
    timing: DeckTiming,
    /// Whether this deck may engage its stretcher in this block: the engine lets one deck
    /// engage per block, so decks whose clips start together do not all reset and seek their
    /// stretchers in the same block.
    may_engage: bool,
    /// The stretcher was engaged in the current block.
    engaged_in_block: bool,
}

/// Where one deck's share of a block went, in nanoseconds (`dj bench engine` reports it for
/// the slowest blocks). Measured with the monotonic clock, which reads the time without a
/// system call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeckTiming {
    /// The deck's whole render.
    pub total_ns: u32,
    /// The time-stretcher's `process` (its periodic analysis and synthesis steps land here).
    pub stretch_ns: u32,
    /// Engaging the stretcher (reset, seek, and running it up to this deck's step phase).
    pub engage_ns: u32,
}

/// Neutral value of each smoothed parameter.
fn neutral(p: usize, cfg: &EngineConfig) -> f32 {
    match p {
        P_GAIN | P_LOW | P_MID | P_HIGH | P_RETURN => 1.0,
        P_HOLD | P_REVERB => 0.0,
        p if p >= P_STEMS => 1.0,
        P_HPF => cfg.filter.min_cutoff_hz.ln() as f32,
        P_LPF => cfg.filter.max_cutoff_hz.ln() as f32,
        P_Q => std::f32::consts::FRAC_1_SQRT_2,
        P_DELAY => 1.0,
        _ => 0.0,
    }
}

impl Deck {
    pub(crate) fn new(cfg: &EngineConfig, block: usize) -> Self {
        let sr = f64::from(cfg.sample_rate_hz);
        let stretcher = SignalsmithStretcher::new(cfg.sample_rate_hz);
        let latency_in = stretcher.input_latency() as f64;
        let latency_out = stretcher.output_latency() as f64;
        let preroll = stretcher.input_latency() * 2;
        let xfade_frames = (cfg.stretch.bypass_crossfade_ms / 1e3 * sr).max(1.0);
        let smoothers =
            std::array::from_fn(|p| Smoother::new(neutral(p, cfg), cfg.gain.param_slew_ms, sr));
        // Ratio is at most 2 (timeline limits), plus catch-up slack.
        let max_in = 4 * block + 64;
        Self {
            sample_rate: sr,
            stretcher,
            latency_in,
            latency_out,
            preroll,
            xfade_step: (1.0 / xfade_frames) as f32,
            edge_fade: (EDGE_FADE_MS / 1e3 * sr).max(1.0),
            preengage_steps: ((PREENGAGE_MS / 1e3 * sr) / PREENGAGE_STEP as f64).ceil() as usize,
            settle: (latency_in + latency_out + 0.02 * sr) as u64,
            max_drift: (cfg.stretch.max_drift_ms / 1e3 * sr).max(1.0),
            warm_at: 0,
            resyncs: 0,
            active: None,
            engaged: false,
            xfade: 0.0,
            cursor: 0,
            vs_pos: 0.0,
            vs_next: u64::MAX,
            vs_fade_below: cfg.varispeed.fade_below_rate as f32,
            isolator: Isolator::new(cfg.eq.low_mid_hz, cfg.eq.mid_high_hz, sr),
            hpf: Svf::new(true, sr),
            lpf: Svf::new(false, sr),
            echo: Echo::new(
                (cfg.echo.max_delay_s * sr) as usize,
                cfg.echo.tail_highpass_hz,
                cfg.echo.tail_lowpass_hz,
                10f64.powf(cfg.echo.hold_ceiling_dbfs / 20.0) as f32,
                sr,
            ),
            smoothers,
            params: std::array::from_fn(|_| vec![0.0; block]),
            rate: vec![0.0; block],
            dry_l: vec![0.0; block],
            dry_r: vec![0.0; block],
            st_l: vec![0.0; block],
            st_r: vec![0.0; block],
            st_in: vec![0.0; 2 * max_in],
            st_out: vec![0.0; 2 * block],
            preroll_buf: vec![0.0; 2 * preroll],
            stagger: 0,
            timing: DeckTiming::default(),
            may_engage: true,
            engaged_in_block: false,
        }
    }

    /// Staggers this deck, the `index`-th of `decks`, so its stretcher's periodic steps fall
    /// at its own share of the step interval and not in the same blocks as the other decks'
    /// (M10 EN-04: four decks engaged together all stepped at once).
    pub(crate) fn set_stagger(&mut self, index: usize, decks: usize) {
        let interval = self.stretcher.step_interval();
        self.stagger = (interval * index / decks.max(1)) as u64;
    }

    /// This block's timing so far.
    pub(crate) fn timing(&self) -> DeckTiming {
        self.timing
    }

    /// Starts a new block: its timing, and whether it engaged.
    pub(crate) fn begin_block(&mut self) {
        self.timing = DeckTiming::default();
        self.engaged_in_block = false;
    }

    /// Allows (or defers) engaging the stretcher in the segments rendered next.
    pub(crate) fn set_may_engage(&mut self, may: bool) {
        self.may_engage = may;
    }

    /// Whether this deck engaged its stretcher in the current block.
    pub(crate) fn engaged_this_block(&self) -> bool {
        self.engaged_in_block
    }

    /// Renders `n` frames starting at output sample `t0` for `clip`, adds them to the bus and
    /// what it sends to the reverb to `send`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render(
        &mut self,
        clip: Option<(&ResolvedClip, &Clip)>,
        cfg: &EngineConfig,
        t0: u64,
        n: usize,
        bus: (&mut [f32], &mut [f32]),
        send: (&mut [f32], &mut [f32]),
    ) {
        let started = Instant::now();
        self.render_inner(clip, cfg, t0, n, bus, send);
        self.timing.total_ns = self.timing.total_ns.saturating_add(nanos(started));
    }

    #[allow(clippy::too_many_arguments)]
    fn render_inner(
        &mut self,
        clip: Option<(&ResolvedClip, &Clip)>,
        cfg: &EngineConfig,
        t0: u64,
        n: usize,
        bus: (&mut [f32], &mut [f32]),
        send: (&mut [f32], &mut [f32]),
    ) {
        let (bus_l, bus_r) = bus;
        let Some((resolved, clip)) = clip else {
            self.active = None;
            return;
        };
        // A clip is its track and where it starts: a new timeline revision continuing the same
        // clip keeps the deck's state, the same track played again later starts afresh.
        let identity = (resolved.track_id, resolved.owned_from);
        if self.active != Some(identity) {
            self.start_clip(clip, cfg, t0);
        }
        self.active = Some(identity);
        // Stem mode: the clip has stem lanes or names its stems, and the track's stems are
        // loaded (ADR 0017, 0025).
        let stems = resolved
            .stems
            .as_deref()
            .filter(|_| clip.lanes.stems.is_some() || clip.sources.is_some());
        let mix = &*resolved.track;
        // A clip that names its stems plays only those (EN-02); where the stems are not
        // loaded it plays the mix if it names the drums, else nothing (never the song twice).
        let mask: [f32; 4] = std::array::from_fn(|k| {
            Stem::ALL
                .get(k)
                .map_or(1.0, |&s| if clip.plays(s) { 1.0 } else { 0.0 })
        });
        let without_stems = if !clip.is_split() || clip.plays(Stem::Drums) {
            1.0
        } else {
            0.0
        };

        // Automation targets, then smoothing.
        let lanes = &clip.lanes;
        let lane_for = |p: usize| match p {
            P_GAIN => lanes.gain.as_ref(),
            P_LOW => lanes.eq_low.as_ref(),
            P_MID => lanes.eq_mid.as_ref(),
            P_HIGH => lanes.eq_high.as_ref(),
            P_HPF => lanes.hpf_hz.as_ref(),
            P_LPF => lanes.lpf_hz.as_ref(),
            P_Q => lanes.filter_q.as_ref(),
            P_SEND => lanes.echo_send.as_ref(),
            P_FEEDBACK => lanes.echo_feedback.as_ref(),
            P_DELAY => lanes.echo_delay_samples.as_ref(),
            P_PITCH => lanes.pitch_semitones.as_ref(),
            P_HOLD => lanes.echo_hold.as_ref(),
            P_RETURN => lanes.echo_return.as_ref(),
            P_REVERB => lanes.reverb_send.as_ref(),
            _ => lanes.stems.as_ref().and_then(|s| stem_lane(s, p - P_STEMS)),
        };
        for p in 0..PARAMS {
            let buf = &mut self.params[p][..n];
            if p >= P_HOLD && lane_for(p).is_none() {
                // An effect lane that is absent costs nothing; it starts from neutral if a
                // later revision adds it.
                let v = neutral(p, cfg);
                buf.fill(v);
                self.smoothers[p].set(v);
                continue;
            }
            fill(lane_for(p), neutral(p, cfg), t0, buf);
            if p == P_HPF || p == P_LPF {
                for v in buf.iter_mut() {
                    *v = v.max(1.0).ln();
                }
            }
            self.smoothers[p].run(buf);
            if p == P_HPF || p == P_LPF {
                for v in buf.iter_mut() {
                    *v = v.exp();
                }
            }
        }

        // Source: bypass path (direct, interpolated) for every sample in the warp span, in the
        // played coordinate (continuous through jumps, ADR 0025).
        let warp = &clip.warp;
        let jumps = resolved.jumps.as_slice();
        let (span_start, span_end) = warp.span().unwrap_or((0, 0));
        // Varispeed (ADR 0025): from its start the tail is read at the lane's rate.
        let varispeed = resolved.varispeed.as_ref().zip(lanes.varispeed.as_ref());
        let vs_start = varispeed.map_or(u64::MAX, |(plan, _)| plan.start);
        if let Some((_, lane)) = varispeed
            && t0 + n as u64 > vs_start
        {
            fill(Some(lane), 1.0, t0, &mut self.rate[..n]);
        }
        for i in 0..n {
            let t = t0 + i as u64;
            let source = Reader {
                source: Source {
                    mix,
                    stems,
                    gains: std::array::from_fn(|k| self.params[P_STEMS + k][i] * mask[k]),
                    without_stems,
                },
                jumps,
            };
            let (l, r) = match varispeed {
                Some((plan, lane)) if t >= vs_start && t <= span_end => {
                    let pos = self.varispeed_position(plan, lane, t);
                    let rate = self.rate[i];
                    self.vs_pos = pos + f64::from(rate);
                    self.vs_next = t + 1;
                    let g = (rate.abs() / self.vs_fade_below).min(1.0);
                    let (l, r) = read_varispeed(&source, pos, f64::from(rate));
                    (l * g, r * g)
                }
                _ => played_at(warp, jumps, t).map_or((0.0, 0.0), |pos| source.sample(pos)),
            };
            self.dry_l[i] = l;
            self.dry_r[i] = r;
        }
        // The stretcher's input uses the stem gains at the block start.
        let track = Reader {
            source: Source {
                mix,
                stems,
                gains: std::array::from_fn(|k| self.params[P_STEMS + k][0] * mask[k]),
                without_stems,
            },
            jumps,
        };

        // Path selection (ADR 0013). The bypass path above already follows the warp map
        // exactly (resampling, so pitch follows the ratio). The stretcher is engaged ahead of
        // time where the timeline needs it, and faded in only once it has warmed up: until its
        // phase has drifted (it drifts while the ratio is not 1), it is phase-locked to the
        // source, so the fade is seamless. Once it may have drifted, switching back to bypass
        // could cancel (two copies of the same audio with arbitrary relative phase), so the
        // deck only returns to bypass where it is silent.
        let in_span = t0 + (n as u64) > span_start && t0 <= span_end;
        let ratio = block_ratio(warp, jumps, t0, n);
        let pitch = self.params[P_PITCH][0];
        let need_now = in_span
            && t0 < vs_start
            && ((ratio - 1.0).abs() > RATIO_EPSILON
                || self.params[P_PITCH][..n]
                    .iter()
                    .any(|p| p.abs() > PITCH_EPSILON));
        let need_soon = (1..=self.preengage_steps).any(|k| {
            let t = t0 + (n as u64) + k as u64 * PREENGAGE_STEP;
            let covered = t <= span_end && t + PREENGAGE_STEP > span_start && t < vs_start;
            covered
                && ((block_ratio(warp, jumps, t, PREENGAGE_STEP as usize) - 1.0).abs()
                    > RATIO_EPSILON
                    || lanes
                        .pitch_semitones
                        .as_ref()
                        .and_then(|l| l.value_at(t))
                        .is_some_and(|p| p.abs() > PITCH_EPSILON))
        });
        let audible = in_span
            && self.params[P_GAIN][..n]
                .iter()
                .any(|g| g.abs() > SILENT_GAIN);
        if self.engaged && !need_now && !need_soon && !audible {
            // Silent: return to bypass at once; the stretcher re-locks when next engaged.
            self.engaged = false;
            self.xfade = 0.0;
        }
        // One deck engages per block (`may_engage`): one waiting a few blocks plays its bypass
        // path, as every deck does until its stretcher is warm.
        if (need_now || need_soon) && !self.engaged && self.may_engage {
            self.engage(warp, &track, t0, ratio);
            self.warm_at = t0 + self.settle;
        }
        if self.engaged {
            // The input cursor normally sits on the warp target; a large error means the
            // timeline's source position jumped (a planner bug). Re-seek and count it.
            let expected =
                played_extrapolated(warp, jumps, t0 as f64 + self.latency_out) + self.latency_in;
            if t0 < vs_start && (expected - self.cursor as f64).abs() > self.max_drift {
                self.resyncs += 1;
                self.engage(warp, &track, t0, ratio);
                self.warm_at = t0 + self.settle;
            }
            self.stretcher.set_pitch_semitones(pitch);
            self.run_stretcher(warp, &track, t0, n);
            // Until the stretcher is warm, the bypass path carries the deck.
            let target = if t0 >= self.warm_at { 1.0 } else { 0.0 };
            for i in 0..n {
                if t0 + i as u64 >= vs_start {
                    // A varispeed tail: the stretcher fades out under the direct read.
                    self.xfade = (self.xfade - self.xfade_step).max(0.0);
                } else if self.xfade < target {
                    self.xfade = (self.xfade + self.xfade_step).min(1.0);
                }
                let x = self.xfade;
                // Linear: at the fade-in the two paths are phase-locked (correlated).
                let (gb, gs) = (1.0 - x, x);
                self.dry_l[i] = self.dry_l[i] * gb + self.st_l[i] * gs;
                self.dry_r[i] = self.dry_r[i] * gb + self.st_r[i] * gs;
            }
            if t0 + n as u64 > vs_start && self.xfade == 0.0 {
                self.engaged = false;
            }
        }

        // Edge fades at the span boundaries; silence outside.
        let (dry_l, dry_r) = (&mut self.dry_l[..n], &mut self.dry_r[..n]);
        for i in 0..n {
            let t = (t0 + i as u64) as f64;
            let from_start = t - span_start as f64;
            let to_end = span_end as f64 - t;
            let g = if from_start < 0.0 || to_end < 0.0 {
                0.0
            } else {
                let e = (from_start / self.edge_fade)
                    .min(to_end / self.edge_fade)
                    .min(1.0);
                (0.5 - 0.5 * (std::f64::consts::PI * e).cos()) as f32
            };
            dry_l[i] *= g;
            dry_r[i] *= g;
        }

        // Trim, EQ, filters, fader.
        let trim = 10f32.powf(clip.trim_db / 20.0);
        for v in dry_l.iter_mut().chain(dry_r.iter_mut()) {
            *v *= trim;
        }
        self.isolator.process(
            dry_l,
            dry_r,
            &self.params[P_LOW][..n],
            &self.params[P_MID][..n],
            &self.params[P_HIGH][..n],
        );
        if lanes.hpf_hz.is_some() {
            self.hpf.process(
                dry_l,
                dry_r,
                &self.params[P_HPF][..n],
                &self.params[P_Q][..n],
            );
        }
        if lanes.lpf_hz.is_some() {
            self.lpf.process(
                dry_l,
                dry_r,
                &self.params[P_LPF][..n],
                &self.params[P_Q][..n],
            );
        }
        let gain = &self.params[P_GAIN][..n];
        for i in 0..n {
            dry_l[i] *= gain[i];
            dry_r[i] *= gain[i];
        }

        // Echo: post-fader send, wet added to the deck output (tails outlive the dry signal).
        if lanes.echo_delay_samples.is_some() {
            // Wet is accumulated into the stretch scratch buffers (free at this point).
            let (wet_l, wet_r) = (&mut self.st_l[..n], &mut self.st_r[..n]);
            wet_l.fill(0.0);
            wet_r.fill(0.0);
            self.echo.process(
                dry_l,
                dry_r,
                wet_l,
                wet_r,
                &EchoParams {
                    send: &self.params[P_SEND][..n],
                    feedback: &self.params[P_FEEDBACK][..n],
                    delay_samples: &self.params[P_DELAY][..n],
                    hold: lanes.echo_hold.as_ref().map(|_| &self.params[P_HOLD][..n]),
                    ret: lanes
                        .echo_return
                        .as_ref()
                        .map(|_| &self.params[P_RETURN][..n]),
                },
            );
            for i in 0..n {
                dry_l[i] += wet_l[i];
                dry_r[i] += wet_r[i];
            }
        }
        // Reverb send: post-fader and post-echo, so an echo can wash into the reverb too.
        if lanes.reverb_send.is_some() {
            let (send_l, send_r) = send;
            let level = &self.params[P_REVERB][..n];
            for i in 0..n {
                send_l[i] += dry_l[i] * level[i];
                send_r[i] += dry_r[i] * level[i];
            }
        }
        for i in 0..n {
            bus_l[i] += dry_l[i];
            bus_r[i] += dry_r[i];
        }
    }

    /// The varispeed tail's played position at output sample `t`: carried on from the last
    /// sample, or (a deck starting inside the tail) from the nearest checkpoint before `t`,
    /// stepping through at most [`VARISPEED_STEP`] lane values.
    fn varispeed_position(&self, plan: &VarispeedPlan, lane: &AutomationLane, t: u64) -> f64 {
        if self.vs_next == t {
            return self.vs_pos;
        }
        let k = (((t - plan.start) / VARISPEED_STEP) as usize).min(plan.checkpoints.len() - 1);
        let mut pos = plan.checkpoints[k];
        for u in plan.start + k as u64 * VARISPEED_STEP..t {
            pos += f64::from(lane.value_at(u).unwrap_or(1.0));
        }
        pos
    }

    /// Times the stretcher had to re-seek after a source jump.
    pub(crate) fn resyncs(&self) -> u64 {
        self.resyncs
    }

    fn start_clip(&mut self, clip: &Clip, cfg: &EngineConfig, t0: u64) {
        self.engaged = false;
        self.vs_next = u64::MAX;
        self.xfade = 0.0;
        // The stretcher is not reset here: it is unused until `engage`, which resets it.
        self.hpf.reset();
        self.lpf.reset();
        self.echo.reset();
        self.isolator = Isolator::new(cfg.eq.low_mid_hz, cfg.eq.mid_high_hz, self.sample_rate);
        // Parameters start at the clip's values (the deck was silent until now).
        let lanes = &clip.lanes;
        let at = |lane: Option<&dj_core::timeline::AutomationLane>, p: LaneParam| {
            lane.and_then(|l| l.value_at(t0)).or(p.neutral())
        };
        let start = [
            at(lanes.gain.as_ref(), LaneParam::Gain),
            at(lanes.eq_low.as_ref(), LaneParam::EqLow),
            at(lanes.eq_mid.as_ref(), LaneParam::EqMid),
            at(lanes.eq_high.as_ref(), LaneParam::EqHigh),
            lanes
                .hpf_hz
                .as_ref()
                .and_then(|l| l.value_at(t0))
                .map(|v| v.max(1.0).ln()),
            lanes
                .lpf_hz
                .as_ref()
                .and_then(|l| l.value_at(t0))
                .map(|v| v.max(1.0).ln()),
            at(lanes.filter_q.as_ref(), LaneParam::FilterQ),
            at(lanes.echo_send.as_ref(), LaneParam::EchoSend),
            at(lanes.echo_feedback.as_ref(), LaneParam::EchoFeedback),
            lanes
                .echo_delay_samples
                .as_ref()
                .and_then(|l| l.value_at(t0)),
            at(lanes.pitch_semitones.as_ref(), LaneParam::PitchSemitones),
        ];
        for (p, lane, param) in [
            (P_HOLD, lanes.echo_hold.as_ref(), LaneParam::EchoHold),
            (P_RETURN, lanes.echo_return.as_ref(), LaneParam::EchoReturn),
            (P_REVERB, lanes.reverb_send.as_ref(), LaneParam::ReverbSend),
        ] {
            self.smoothers[p].set(at(lane, param).unwrap_or_else(|| neutral(p, cfg)));
        }
        for (p, value) in start.into_iter().enumerate() {
            self.smoothers[p].set(value.unwrap_or_else(|| neutral(p, cfg)));
        }
        for k in 0..4 {
            let value = lanes
                .stems
                .as_ref()
                .and_then(|s| stem_lane(s, k))
                .and_then(|l| l.value_at(t0))
                .unwrap_or(1.0);
            self.smoothers[P_STEMS + k].set(value);
        }
    }

    /// Starts the stretcher so its output is aligned with the warp target from `t0` on.
    fn engage(&mut self, warp: &WarpMap, track: &Reader<'_>, t0: u64, ratio: f64) {
        let started = Instant::now();
        let stretch_before = self.timing.stretch_ns;
        self.stretcher.reset();
        // The stretcher steps at its first output after a reset and every interval after.
        // Starting it `early` frames before `t0` (and discarding them) puts its steps at this
        // deck's phase of the interval (`set_stagger`).
        let interval = self.stretcher.step_interval() as u64;
        let early = if interval > 0 {
            ((t0 % interval + interval - self.stagger % interval) % interval).min(t0)
        } else {
            0
        };
        let start = t0 - early;
        let lead = played_extrapolated(warp, track.jumps, start as f64 + self.latency_out)
            + self.latency_in;
        self.cursor = lead.round() as i64;
        let pre = self.preroll as i64;
        for k in 0..self.preroll {
            let (l, r) = track.sample((self.cursor - pre + k as i64) as f64);
            self.preroll_buf[2 * k] = l;
            self.preroll_buf[2 * k + 1] = r;
        }
        self.stretcher.seek(&self.preroll_buf, ratio.max(0.25));
        let block = self.st_l.len() as u64;
        let mut t = start;
        while t < t0 {
            let n = (t0 - t).min(block);
            self.run_stretcher(warp, track, t, n as usize);
            t += n;
        }
        self.engaged = true;
        self.engaged_in_block = true;
        self.xfade = 0.0;
        // The stretcher's own time inside the engagement counts as engaging, not as a step.
        self.timing.stretch_ns = stretch_before;
        self.timing.engage_ns = self.timing.engage_ns.saturating_add(nanos(started));
    }

    /// Produces `n` stretched frames into `st_l`/`st_r`. The input cursor is corrected every
    /// block towards the warp target (plus the stretcher's latency), so drift cannot accumulate.
    fn run_stretcher(&mut self, warp: &WarpMap, track: &Reader<'_>, t0: u64, n: usize) {
        let target =
            played_extrapolated(warp, track.jumps, (t0 + n as u64) as f64 + self.latency_out)
                + self.latency_in;
        let max_in = self.st_in.len() / 2;
        let frames_in = ((target.round() as i64) - self.cursor).clamp(0, max_in as i64) as usize;
        for k in 0..frames_in {
            let (l, r) = track.sample((self.cursor + k as i64) as f64);
            self.st_in[2 * k] = l;
            self.st_in[2 * k + 1] = r;
        }
        let started = Instant::now();
        self.stretcher
            .process(&self.st_in[..2 * frames_in], &mut self.st_out[..2 * n]);
        self.timing.stretch_ns = self.timing.stretch_ns.saturating_add(nanos(started));
        self.cursor += frames_in as i64;
        for i in 0..n {
            self.st_l[i] = self.st_out[2 * i];
            self.st_r[i] = self.st_out[2 * i + 1];
        }
    }
}

/// Nanoseconds since `started`, saturating.
#[inline]
fn nanos(started: Instant) -> u32 {
    u32::try_from(started.elapsed().as_nanos()).unwrap_or(u32::MAX)
}

/// Playback ratio over a block (1.0 where the warp does not cover it).
fn block_ratio(warp: &WarpMap, jumps: &[Jump], t0: u64, n: usize) -> f64 {
    match (
        played_at(warp, jumps, t0),
        played_at(warp, jumps, t0 + n as u64),
    ) {
        (Some(a), Some(b)) => (b - a) / n as f64,
        _ => warp
            .ratio_at(t0)
            .or_else(|| warp.ratio_at(t0 + n as u64 - 1))
            .unwrap_or(1.0),
    }
}

/// Played minus source position at output time `t` (0 before the first jump).
#[inline]
fn offset_at(jumps: &[Jump], t: f64) -> f64 {
    let k = jumps.partition_point(|j| j.out as f64 <= t);
    if k == 0 { 0.0 } else { jumps[k - 1].after }
}

/// Played position at output sample `t`, or `None` outside the playing span.
#[inline]
fn played_at(warp: &WarpMap, jumps: &[Jump], t: u64) -> Option<f64> {
    let source = warp.source_at(t)?;
    Some(if jumps.is_empty() {
        source
    } else {
        source + offset_at(jumps, t as f64)
    })
}

/// Played position at (fractional) output time `t`, extrapolating linearly beyond the anchors.
fn played_extrapolated(warp: &WarpMap, jumps: &[Jump], t: f64) -> f64 {
    let source = warp_extrapolated(warp, t);
    if jumps.is_empty() {
        source
    } else {
        source + offset_at(jumps, t)
    }
}

/// Source position at (fractional) output time `t`, extrapolating linearly beyond the anchors.
fn warp_extrapolated(warp: &WarpMap, t: f64) -> f64 {
    let anchors = &warp.anchors;
    let (Some(first), Some(last)) = (anchors.first(), anchors.last()) else {
        return 0.0;
    };
    let seg = if t <= first.output_sample as f64 {
        (anchors[0], anchors[1.min(anchors.len() - 1)])
    } else if t >= last.output_sample as f64 {
        (anchors[anchors.len().saturating_sub(2)], *last)
    } else {
        let after = anchors
            .partition_point(|a| (a.output_sample as f64) <= t)
            .clamp(1, anchors.len() - 1);
        (anchors[after - 1], anchors[after])
    };
    let (a, b) = seg;
    let span = (b.output_sample as f64 - a.output_sample as f64).max(1.0);
    let from = a.leaves_from();
    let slope = (b.source_frame - from) / span;
    from + slope * (t - a.output_sample as f64)
}

/// A varispeed read at played position `pos` moving at `rate`: one read up to native speed;
/// faster, the average of reads spread over the frames passed (a box filter: a spin-back
/// would otherwise alias badly).
#[inline]
fn read_varispeed(reader: &Reader<'_>, pos: f64, rate: f64) -> (f32, f32) {
    let span = rate.abs();
    if span <= 1.0 {
        return reader.sample(pos);
    }
    let taps = (span.ceil() as usize).min(VARISPEED_MAX_TAPS);
    let (mut l, mut r) = (0.0, 0.0);
    for j in 0..taps {
        let (x, y) = reader.sample(pos + rate * j as f64 / taps as f64);
        l += x;
        r += y;
    }
    let w = 1.0 / taps as f32;
    (l * w, r * w)
}

/// The lane of stem `k` (in `Stem::ALL` order).
fn stem_lane(
    s: &dj_core::timeline::StemLanes,
    k: usize,
) -> Option<&dj_core::timeline::AutomationLane> {
    match k {
        0 => s.drums.as_ref(),
        1 => s.bass.as_ref(),
        2 => s.vocals.as_ref(),
        _ => s.other.as_ref(),
    }
}

/// What a deck reads at a played position: its source through the clip's jumps. Inside a
/// jump's crossfade it reads both the position before the jump (running on to the frame the
/// jump leaves) and the one after (running up to the frame it lands on), equal-power, so the
/// signal stays continuous and the beat jumped to arrives whole at the jump.
struct Reader<'a> {
    source: Source<'a>,
    jumps: &'a [Jump],
}

impl Reader<'_> {
    #[inline]
    fn sample(&self, pos: f64) -> (f32, f32) {
        if self.jumps.is_empty() {
            return self.source.sample(pos);
        }
        // The first jump not yet reached.
        let k = self.jumps.partition_point(|j| j.at <= pos);
        let offset = if k == 0 { 0.0 } else { self.jumps[k - 1].after };
        if let Some(j) = self.jumps.get(k)
            && j.xfade > 0.0
            && pos >= j.at - j.xfade
        {
            let x = (pos - (j.at - j.xfade)) / j.xfade;
            let quarter = std::f64::consts::FRAC_PI_2 * x;
            let (g_old, g_new) = (quarter.cos() as f32, quarter.sin() as f32);
            let (ol, or) = self.source.sample(pos - j.before);
            let (nl, nr) = self.source.sample(pos - j.after);
            return (ol * g_old + nl * g_new, or * g_old + nr * g_new);
        }
        self.source.sample(pos - offset)
    }
}

/// What a deck reads: the mix, or, inside a stem window, its stems weighted by their gains.
struct Source<'a> {
    mix: &'a TrackBuffer,
    stems: Option<&'a StemBuffers>,
    /// Each stem's gain (in `Stem::ALL` order): its lane times whether the clip plays it.
    gains: [f32; 4],
    /// The mix's gain outside the stems' windows: 1, or 0 for a clip that names its stems
    /// and leaves the drums out (EN-02).
    without_stems: f32,
}

impl Source<'_> {
    #[inline]
    fn sample(&self, pos: f64) -> (f32, f32) {
        // Outside the stems' windows every stem gain is 1, and the stems sum to the mix (a
        // clip that names its stems has windows over all it plays, ADR 0025).
        let Some(window) = self.stems.and_then(|s| s.window_at(pos)) else {
            let (l, r) = self.mix.sample(pos);
            return (l * self.without_stems, r * self.without_stems);
        };
        let local = pos - window.start as f64;
        let (mut l, mut r) = (0.0, 0.0);
        for (stem, g) in window.stems.iter().zip(self.gains) {
            if let Some(buf) = stem {
                let (x, y) = buf.sample(local);
                l += x * g;
                r += y * g;
            }
        }
        (l, r)
    }
}
