//! Predicting how a transition will sound before choosing it (M8, TR-09).
//!
//! From the two songs' momentary loudness (the analysis measures it every 0.1 s) and the
//! technique's gain automation, the mix's momentary loudness through the transition, and from
//! it the scorecard's S1 (hole) and S2 (jump) with the audit's own definitions (ADR 0022). The
//! automation follows `compile.rs`, including how it holds the outgoing song up while the
//! incoming one is too quiet to carry the mix. The EQ's low band and the filters are modelled
//! per band (TX-01): each beat's power in the engine EQ's three bands (AN-01) is weighed by
//! what the automation lets through, and from the low band the scorecard's S5 (bass clash).

use dj_core::config::PlannerConfig;
use dj_core::transition::{
    AcapellaDirection, FilterSweep, TemplateKind, TempoPlan, TransitionSpec,
};

use crate::clock::SyncClock;
use crate::compile::{
    ECHO_DRY_STOP_S, FILL_TOLERANCE_LU, echo_of, fill_gain, filter_of, swap_from,
};
use crate::track::Prepared;

/// Step of the predicted curves, seconds (the analysis' momentary hop).
const STEP_S: f64 = 0.1;
/// The momentary window, seconds.
const MOMENTARY_S: f64 = 0.4;
/// S1 judges the quietest 1.5 s inside the transition.
const HOLE_WINDOW_S: f64 = 1.5;
/// S2 judges rises over half a second, from 1 s before the transition to 2 s after it.
const JUMP_LAG_S: f64 = 0.5;
const JUMP_BEFORE_S: f64 = 1.0;
const JUMP_AFTER_S: f64 = 2.0;
/// Silence, LUFS.
const FLOOR_DB: f64 = -70.0;
/// S5 counts time both bass bands are within this of their body level, dB (as the audit).
const BASS_CLASH_DB: f64 = -6.0;
/// The audit's key-clash gate counts time both songs are within this of their body, dB.
const AUDIBLE_DB: f64 = 15.0;
/// The engine EQ's three bands for the filter model, Hz: low, mid and high, each as the range
/// its power is assumed to spread over evenly on a log scale.
const BAND_RANGES_HZ: [(f64, f64); 3] = [(30.0, 250.0), (250.0, 4_000.0), (4_000.0, 16_000.0)];
/// Points per band where the filter response is sampled.
const BAND_POINTS: usize = 6;
/// The frequencies, Hz, where each band's response is sampled: spread geometrically over the
/// band. Made once (PF-06): `powf` here was the planner's hottest call.
static BAND_FREQS: std::sync::LazyLock<[[f64; BAND_POINTS]; 3]> = std::sync::LazyLock::new(|| {
    BAND_RANGES_HZ.map(|(lo, hi)| {
        std::array::from_fn(|k| lo * (hi / lo).powf((k as f64 + 0.5) / BAND_POINTS as f64))
    })
});
/// The filters' resting cutoffs, Hz (compile's open high-pass and low-pass).
const HPF_OPEN_HZ: f64 = 20.0;
const LPF_OPEN_HZ: f64 = 20_000.0;

/// What the EQ and the filters let through of each band (low, mid, high) at a moment: power
/// multipliers.
type BandFn<'a> = Box<dyn Fn(f64) -> [f64; 3] + 'a>;

/// Nothing filtered.
const OPEN: [f64; 3] = [1.0, 1.0, 1.0];

/// The power each band keeps through a high-pass at `hpf` and a low-pass at `lpf` (second
/// order, the engine's state-variable filters at Butterworth Q), times the low band's EQ gain
/// `eq_low` (amplitude).
fn through(hpf: f64, lpf: f64, eq_low: f64) -> [f64; 3] {
    let mut out = [0.0; 3];
    for (o, points) in out.iter_mut().zip(BAND_FREQS.iter()) {
        let mut sum = 0.0;
        for &f in points {
            let h = (f / hpf.max(1.0)).powi(4);
            let l = (f / lpf.max(1.0)).powi(4);
            sum += h / (1.0 + h) / (1.0 + l);
        }
        *o = sum / BAND_POINTS as f64;
    }
    out[0] *= eq_low.clamp(0.0, 1.0).powi(2);
    out
}

/// A cutoff moving geometrically from `from` at `x = 0` to `to` at `x = 1` (held outside).
fn sweep(from: f64, to: f64, x: f64) -> f64 {
    from * (to / from).powf(x.clamp(0.0, 1.0))
}

/// A gain held at `before` until `a`, linear to `after` at `b`, held after.
fn ramp(before: f64, after: f64, a: f64, b: f64, x: f64) -> f64 {
    if x <= a {
        before
    } else if x >= b {
        after
    } else {
        before + (after - before) * (x - a) / (b - a).max(1e-9)
    }
}

/// What a transition is predicted to do to the mix's loudness.
#[derive(Clone, Debug, PartialEq)]
pub struct Prediction {
    /// S1: the mix's quietest 1.5 s inside the transition below the quieter body level, LU.
    pub hole_lu: f64,
    /// S2: the largest rise over half a second around the transition beyond the songs' own
    /// nearby, dB.
    pub jump_db: f64,
    /// S5: beats inside the transition during which both songs' bass sounds within 6 dB of
    /// its body level, through the faders and the EQ (0 without the bass levels).
    pub bass_clash_beats: f64,
    /// Seconds inside the transition during which both songs sound within 15 dB of their
    /// bodies: what the scorecard's key-clash gate counts when the keys clash.
    pub both_audible_s: f64,
    /// S6: bars inside the transition during which both songs sing (a vocal line of each, its
    /// song within 15 dB of its body), when both songs' vocal lines are known (TX-05).
    pub vocal_clash_bars: Option<f64>,
    /// S11: the outgoing song is gone while one of its lines sings (in the beat before it falls
    /// 20 dB under its body for good), when its vocal lines are known; never for an echo-out,
    /// which carries the line out on purpose (TX-05).
    pub vocal_cut: Option<bool>,
    /// Time of the curves' first value, seconds from the pivot.
    pub from_s: f64,
    /// Seconds between values.
    pub step_s: f64,
    /// The mix's predicted momentary loudness, LUFS (normalized songs).
    pub mix: Vec<f64>,
    /// The outgoing song's part of it, LUFS.
    pub a: Vec<f64>,
    /// The incoming song's part of it, LUFS.
    pub b: Vec<f64>,
}

/// A synced transition's beat clock as compile plays it: master beat against mix time `u`
/// (seconds from the pivot). The tempo ramps from A's to B's (harmonically) over the ramp, so
/// A's native time drifts from the output's: at a 4 % gap over 32 beats by 0.4 s at the swap
/// (TX-10: B's entry predicted that early hid a hole and a jump). Without a clock (a grid that
/// does not cover the ramp, which compile refuses) A's own beats stand in.
struct Beats<'a> {
    a: &'a Prepared,
    b: &'a Prepared,
    a0: f64,
    b0: f64,
    ratio: f64,
    /// The pivot's native time in A.
    pivot_s: f64,
    /// Mix time of each master beat from `first` on, a whole beat apart.
    times: Vec<f64>,
    /// The master beat of `times[0]`.
    first: f64,
}

impl<'a> Beats<'a> {
    fn new(
        a: &'a Prepared,
        b: &'a Prepared,
        spec: &TransitionSpec,
        cfg: &PlannerConfig,
        (a0, b0): (usize, usize),
        ratio: f64,
    ) -> Self {
        let clock = SyncClock::new(
            a,
            a0,
            b,
            b0,
            ratio,
            spec.length_beats,
            cfg.tempo.ramp_max_change_per_bar,
        );
        let (times, first) = clock.map_or((Vec::new(), 0.0), |c| {
            let pivot = c.time_of(0.0, 0.0);
            let n = c.before + c.length + c.after;
            let first = -f64::from(c.before);
            (
                (0..=n)
                    .map(|k| c.time_of(0.0, first + f64::from(k)) - pivot)
                    .collect(),
                first,
            )
        });
        Self {
            a,
            b,
            a0: a0 as f64,
            b0: b0 as f64,
            ratio,
            pivot_s: spec.outgoing_s,
            times,
            first,
        }
    }

    /// The master beat at mix time `u`: A's own beats before the ramp, B's after it.
    fn master(&self, u: f64) -> Option<f64> {
        let (Some(&t0), Some(&t1)) = (self.times.first(), self.times.last()) else {
            return self.a.beat_index_at(self.pivot_s + u).map(|j| j - self.a0);
        };
        let last = self.first + (self.times.len() - 1) as f64;
        if u <= t0 {
            let start = self.a.beat_time(self.a0 + self.first)?;
            return self.a.beat_index_at(start + (u - t0)).map(|j| j - self.a0);
        }
        if u >= t1 {
            let jb = self.b0 + self.ratio * last;
            let start = self.b.beat_time(jb)?;
            let j = self.b.beat_index_at(start + (u - t1))?;
            return Some(last + (j - jb) / self.ratio.max(1e-9));
        }
        let i = self.times.partition_point(|&t| t <= u).saturating_sub(1);
        let span = (self.times[i + 1] - self.times[i]).max(1e-9);
        Some(self.first + i as f64 + (u - self.times[i]) / span)
    }

    /// A's source time at mix time `u`.
    fn a_src(&self, u: f64) -> Option<f64> {
        if self.times.is_empty() {
            return Some(self.pivot_s + u);
        }
        self.master(u).and_then(|m| self.a.beat_time(self.a0 + m))
    }

    /// The mix time of master beat `m`, from the pivot.
    fn u_of(&self, m: f64) -> Option<f64> {
        let (Some(&t0), Some(&t1)) = (self.times.first(), self.times.last()) else {
            return self.a.beat_time(self.a0 + m).map(|t| t - self.pivot_s);
        };
        let k = m - self.first;
        let last = (self.times.len() - 1) as f64;
        if k <= 0.0 {
            let start = self.a.beat_time(self.a0 + self.first)?;
            return self.a.beat_time(self.a0 + m).map(|t| t0 + (t - start));
        }
        if k >= last {
            let jb = self.b0 + self.ratio * (self.first + last);
            let start = self.b.beat_time(jb)?;
            return self
                .b
                .beat_time(jb + self.ratio * (k - last))
                .map(|t| t1 + (t - start));
        }
        let i = k.floor() as usize;
        Some(self.times[i] + (k - i as f64) * (self.times[i + 1] - self.times[i]))
    }
}

/// One song's part: where its source is at mix time `u` (seconds from the pivot), and its
/// fader.
struct Part<'a> {
    track: &'a Prepared,
    src: Box<dyn Fn(f64) -> Option<f64> + 'a>,
    gain: Box<dyn Fn(f64) -> f64 + 'a>,
    bands: BandFn<'a>,
}

impl Part<'_> {
    /// The share of the song's power at source time `src` that the EQ and filters let
    /// through at mix time `t` (1 without band levels).
    fn kept(&self, t: f64, src: f64) -> f64 {
        let w = (self.bands)(t);
        if w == OPEN {
            return 1.0;
        }
        self.track
            .band_shares_at(src)
            .map_or(1.0, |s| s.iter().zip(&w).map(|(s, w)| s * w).sum())
    }

    /// Its bass at mix time `u` relative to its body bass level, dB, through fader and EQ.
    fn bass_db(&self, u: f64) -> Option<f64> {
        let g = (self.gain)(u);
        let src = (self.src)(u)?;
        let level = self.track.bass_db_at(src)?;
        let p = g * g * (self.bands)(u)[0];
        Some(if p <= 1e-9 {
            f64::NEG_INFINITY
        } else {
            level + 10.0 * p.log10()
        })
    }

    /// Power the part adds to the mix's momentary loudness sample at `u`. As in the audit,
    /// the sample at `u` covers the 400 ms ending one step later. The song's own momentary
    /// level (normalized) there, times its fader's mean power over the window.
    fn power(&self, u: f64) -> f64 {
        let end = u + STEP_S;
        // From 100 ms blocks when the analysis has them: each block of what is actually
        // played, with the fader at that block (a break just before a cut, or the silence at
        // the head of an entry, shows; the 400 ms series would smear the unplayed audio in).
        let n = (MOMENTARY_S / STEP_S).round() as usize;
        let blocks: Option<Vec<f64>> = (0..n)
            .map(|k| {
                let t = end - (k as f64 + 0.5) * STEP_S;
                let g = (self.gain)(t);
                if g <= 0.0 {
                    return Some(0.0);
                }
                let src = (self.src)(t)?;
                self.track
                    .block_power(src)
                    .map(|p| g * g * self.kept(t, src) * p)
            })
            .collect();
        if self.track.has_blocks()
            && let Some(b) = blocks
        {
            return b.iter().sum::<f64>() / n as f64;
        }
        let Some(src) = (self.src)(end) else {
            return 0.0;
        };
        let Some(level) = self.track.momentary_db(src) else {
            return 0.0;
        };
        let n = (MOMENTARY_S / STEP_S).round() as usize;
        let g2 = (0..n)
            .map(|k| (self.gain)(end - (k as f64 + 0.5) * STEP_S).powi(2))
            .sum::<f64>()
            / n as f64;
        g2 * self.kept(end, src) * 10f64.powf(level / 10.0)
    }
}

/// An echo-out's echo: what the outgoing song's dry signal feeds into the delay.
struct Echo<'a> {
    track: &'a Prepared,
    outgoing_s: f64,
    /// Seconds of build before the pivot, while the send rises.
    build: f64,
    delay: f64,
    send: f64,
    feedback: f64,
    /// Seconds after the pivot from which no repeat sounds (the feedback has closed).
    tail: f64,
}

impl Echo<'_> {
    /// Repeats sounding in the momentary sample at `u` (the 400 ms ending one step later).
    fn power(&self, u: f64) -> f64 {
        let end = u + STEP_S;
        let mut p = 0.0;
        for n in 1..=MAX_REPEATS {
            let g = self.send * self.feedback.powi(n as i32 - 1);
            if g < 1e-3 {
                break;
            }
            let x = end - f64::from(n) * self.delay;
            if x < -self.build || x >= 0.0 || end > self.tail + STEP_S {
                continue;
            }
            let send = self.send * ((x + self.build) / self.build.max(1e-3)).clamp(0.0, 1.0);
            let Some(level) = self.track.momentary_db(self.outgoing_s + x) else {
                continue;
            };
            let g = send * self.feedback.powi(n as i32 - 1);
            // Repeats past the tail's end are gone: the feedback closed over its last beat.
            p += g * g * 10f64.powf(level / 10.0);
        }
        p
    }
}

/// What sounds beside the two songs' parts (an echo's repeats, a held loop, a reverb tail):
/// its power in the momentary sample at `u`.
type Extra<'a> = Box<dyn Fn(f64) -> f64 + 'a>;

/// Most repeats of an echo counted (each `feedback` quieter; counting stops at −60 dB).
const MAX_REPEATS: u32 = 64;

fn db(p: f64) -> f64 {
    if p <= 1e-7 {
        FLOOR_DB
    } else {
        (10.0 * p.log10()).max(FLOOR_DB)
    }
}

fn power_mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return FLOOR_DB;
    }
    db(values.iter().map(|v| 10f64.powf(v / 10.0)).sum::<f64>() / values.len() as f64)
}

/// The audit's momentary meter window, seconds: a song that stops still reads this long.
const METER_WINDOW_S: f64 = 0.4;

/// The largest rise over `JUMP_LAG_S` in `mix` (`(time, level)` every `STEP_S`) that touches
/// `lo..=hi`, as the audit counts S2: a rise wholly before B enters or after A (and its
/// echo) has gone is one song's own.
fn largest_rise_touching(mix: &[(f64, f64)], lo: f64, hi: f64) -> f64 {
    let lag = (JUMP_LAG_S / STEP_S).round() as usize;
    if mix.len() <= lag {
        return 0.0;
    }
    (0..mix.len() - lag)
        .filter(|&i| mix[i].0 <= hi + 1e-9 && mix[i + lag].0 >= lo - 1e-9)
        .map(|i| mix[i + lag].1 - mix[i].1)
        .fold(0.0f64, f64::max)
}

/// The largest rise over `JUMP_LAG_S` in a series sampled every `STEP_S`.
fn largest_rise(levels: &[f64]) -> f64 {
    let lag = (JUMP_LAG_S / STEP_S).round() as usize;
    if levels.len() <= lag {
        return 0.0;
    }
    (0..levels.len() - lag)
        .map(|i| levels[i + lag] - levels[i])
        .fold(0.0f64, f64::max)
}

/// Equal-power rise from 0 at `x = 0` to 1 at `x = 1`.
fn rise(x: f64) -> f64 {
    (std::f64::consts::FRAC_PI_2 * x.clamp(0.0, 1.0)).sin()
}

/// Equal-power fall from 1 at `x = 0` to 0 at `x = 1`.
fn fall(x: f64) -> f64 {
    (std::f64::consts::FRAC_PI_2 * x.clamp(0.0, 1.0)).cos()
}

/// S6 for a song, as the audit judges a voice: it is heard when its line sings, its clip
/// plays there (a song's lines stop where its clip stops: here, its fader is up) and its song
/// is within `audible_db` of its body.
fn sings(part: &Part<'_>, u: f64, level: f64, body: f64, audible_db: f64) -> bool {
    (part.gain)(u) > 0.0
        && level >= body - audible_db
        && (part.src)(u).is_some_and(|t| part.track.singing(t) == Some(true))
}

/// S6 and S11 from the predicted curves (TX-05), as the audit counts them (`dj-audit`'s
/// `vocals`): the bars both songs sing within 15 dB of their bodies; and whether the outgoing
/// song sings in the beat before it falls 20 dB under its body for good (or the transition's
/// end, if it never does), unless it echoes out. Each `None` when the lines it needs are
/// unknown.
fn vocals(
    part_a: &Part<'_>,
    part_b: &Part<'_>,
    (curve_a, curve_b): (&[f64], &[f64]),
    (body_a, body_b): (f64, f64),
    (from, window): (f64, (f64, f64)),
    period: f64,
    echoes_out: bool,
) -> (Option<f64>, Option<bool>) {
    let a_known = part_a.track.vocal_lines().is_some();
    let b_known = part_b.track.vocal_lines().is_some();
    if !a_known {
        return (None, None);
    }
    let u_of = |k: usize| from + k as f64 * STEP_S;
    let inside: Vec<usize> = (0..curve_a.len())
        .filter(|&k| {
            let u = u_of(k);
            u >= window.0 - STEP_S / 2.0 && u <= window.1 + STEP_S / 2.0
        })
        .collect();
    let clash = b_known.then(|| {
        let steps = inside
            .iter()
            .filter(|&&k| {
                let u = u_of(k);
                sings(part_a, u, curve_a[k], body_a, AUDIBLE_DB)
                    && sings(part_b, u, curve_b[k], body_b, AUDIBLE_DB)
            })
            .count();
        steps as f64 * STEP_S / (4.0 * period).max(1e-3)
    });
    if echoes_out {
        return (clash, Some(false));
    }
    // The first step from which A stays gone to the transition's end.
    let mut gone = inside.last().copied().unwrap_or(0);
    for &k in inside.iter().rev() {
        if curve_a[k] >= body_a - GONE_DB {
            break;
        }
        gone = k;
    }
    let first = inside.first().copied().unwrap_or(0);
    let beat = (period / STEP_S).round().max(1.0) as usize;
    let cut = (gone.saturating_sub(beat).max(first)..gone)
        .any(|k| sings(part_a, u_of(k), curve_a[k], body_a, GONE_DB));
    (clash, Some(cut))
}

/// S11 counts a song gone this far under its body, dB (as the audit).
const GONE_DB: f64 = 20.0;

/// Predicts S1 and S2 for `spec` between `a` and `b`. `None` when either song lacks the
/// loudness or grid the prediction needs.
pub(crate) fn predict(
    a: &Prepared,
    b: &Prepared,
    spec: &TransitionSpec,
    cfg: &PlannerConfig,
) -> Option<Prediction> {
    let (body_a, body_b) = (a.body_db()?, b.body_db()?);
    let tr = &cfg.transitions;
    let period = a.beat_period().unwrap_or(0.5);
    let native_a = move |u: f64| Some(spec.outgoing_s + u);
    let native_b = move |u: f64| Some(spec.incoming_s + u);
    // The outgoing fader held up where the incoming song is too quiet (compile's fill),
    // between `before` (A just before) and `after` (B just after) over the transition.
    let held = move |u: f64, from: f64, whole: f64, template: f64, gb: f64, b_at: f64| -> f64 {
        let before = a.level_db(spec.outgoing_s - 1.5);
        let after = b.level_db(b_at + 3.0);
        let target = before + (after - before) * ((u - from) / whole.max(1e-3)).clamp(0.0, 1.0);
        let fill = fill_gain(
            a.level_db(spec.outgoing_s + u),
            b.level_db(spec.incoming_s + u),
            gb,
            target,
        );
        template.max(fill)
    };
    // B landing on the pivot (a cut and TX-09's unsynced moments).
    let lands = move || Part {
        track: b,
        src: Box::new(native_b),
        gain: Box::new(|u| if u >= 0.0 { 1.0 } else { 0.0 }),
        bands: Box::new(|_| OPEN),
    };
    let bar = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1))) * period;
    // A synced transition's clock, as compile plays it.
    let beats = match spec.tempo {
        TempoPlan::Synced { beats_ratio, .. } => spec
            .outgoing_bar
            .and_then(|bar| a.downbeat_index(bar))
            .zip(spec.incoming_bar.and_then(|bar| b.downbeat_index(bar)))
            .map(|ab| Beats::new(a, b, spec, cfg, ab, beats_ratio)),
        _ => None,
    };
    let beats = beats.as_ref();
    let moment = spec.params.moment.unwrap_or_default();
    let (part_a, part_b, extra, window): (Part<'_>, Part<'_>, Option<Extra<'_>>, (f64, f64)) =
        match (spec.template, spec.tempo) {
            (TemplateKind::EchoHold, _) => {
                // A's last bar fills the echo without its low end, then the held echo repeats
                // it until the pivot (TX-09).
                let hold = spec.length_s;
                let fill = -hold - bar;
                let eq_from = fill - period;
                let looped = Part {
                    track: a,
                    src: Box::new(move |u: f64| {
                        (u >= -hold && u < 0.0)
                            .then(|| spec.outgoing_s + fill + (u + hold).rem_euclid(bar))
                    }),
                    gain: Box::new(move |u| if u >= -hold && u < 0.0 { 1.0 } else { 0.0 }),
                    bands: Box::new(|_| through(HPF_OPEN_HZ, LPF_OPEN_HZ, 0.0)),
                };
                (
                    Part {
                        track: a,
                        src: Box::new(native_a),
                        gain: Box::new(move |u| ramp(1.0, 0.0, -hold - ECHO_DRY_STOP_S, -hold, u)),
                        bands: Box::new(move |u| {
                            through(HPF_OPEN_HZ, LPF_OPEN_HZ, ramp(1.0, 0.0, eq_from, fill, u))
                        }),
                    },
                    lands(),
                    Some(Box::new(move |u| looped.power(u))),
                    (eq_from, 0.0),
                )
            }
            (TemplateKind::ReverbWash, _) => {
                // A's send rises over the wash as its fader eases to `wash_dry`; from the pivot
                // the reverb's tail (its input high-passed: A without its low band) falls by
                // 60 dB over the engine's decay (TX-09).
                let wash = spec.length_s;
                let (send, dry) = (
                    f64::from(cfg.moments.wash_send),
                    f64::from(cfg.moments.wash_dry),
                );
                let decay = a.reverb_decay_s().max(0.1);
                let gain = move |u: f64| {
                    if u >= 0.0 {
                        0.0
                    } else {
                        ramp(1.0, dry, -wash, -ECHO_DRY_STOP_S, u)
                    }
                };
                let fed = move |u: f64| -> f64 {
                    let s = send * ((u + wash) / wash.max(1e-3)).clamp(0.0, 1.0);
                    let src = spec.outgoing_s + u;
                    let above_bass = a.band_shares_at(src).map_or(1.0, |b| 1.0 - b[0]);
                    a.momentary_db(src).map_or(0.0, |l| {
                        (s * gain(u)).powi(2) * above_bass * 10f64.powf(l / 10.0)
                    })
                };
                let wet = move |u: f64| -> f64 {
                    if u < -wash {
                        0.0
                    } else if u < 0.0 {
                        fed(u)
                    } else {
                        fed(-STEP_S) * 10f64.powf(-6.0 * u / decay)
                    }
                };
                (
                    Part {
                        track: a,
                        src: Box::new(native_a),
                        gain: Box::new(gain),
                        bands: Box::new(|_| OPEN),
                    },
                    lands(),
                    Some(Box::new(wet)),
                    (-wash, decay),
                )
            }
            (TemplateKind::RollDrop, _) => {
                // A's roll: each loop from the roll's first downbeat, the loops halving, under
                // a high-pass rising over the roll; silent over the gap (TX-09).
                let loops = crate::compile::roll_loops(moment.beats);
                let beats: f64 = loops.iter().sum();
                // As compile: the roll starts `beats` whole beats before the pivot's beat, at
                // the local beat there.
                let start = a
                    .beat_index_at(spec.outgoing_s)
                    .and_then(|j| a.beat_time(j.round() - beats))
                    .unwrap_or(spec.outgoing_s - beats * period);
                let local = (spec.outgoing_s - start) / beats.max(1.0);
                let len = beats * local;
                let gap = f64::from(moment.gap_beats) * local;
                let top = f64::from(cfg.moments.roll_highpass_hz);
                let src = move |u: f64| -> Option<f64> {
                    if u < -len {
                        return Some(spec.outgoing_s + u);
                    }
                    let mut x = u + len;
                    for seg in &loops {
                        let d = seg * local;
                        if x < d {
                            return Some(start + x);
                        }
                        x -= d;
                    }
                    None
                };
                (
                    Part {
                        track: a,
                        src: Box::new(src),
                        gain: Box::new(move |u| {
                            if u >= 0.0 {
                                0.0
                            } else {
                                ramp(1.0, 0.0, -gap - ECHO_DRY_STOP_S, -gap, u)
                            }
                        }),
                        bands: Box::new(move |u| {
                            through(
                                sweep(HPF_OPEN_HZ, top, (u + len) / len.max(1e-3)),
                                LPF_OPEN_HZ,
                                1.0,
                            )
                        }),
                    },
                    lands(),
                    None,
                    (-len, 0.0),
                )
            }
            (TemplateKind::Reset, _) => {
                // A brake: the rate falls linearly to 0 over the reset, the level following the
                // rate below a quarter; a spin-back: the rate pulled to `spin_back_rate` over a
                // quarter beat while the fader falls (TX-09). Pitch is not modelled.
                let len = spec.length_s;
                let q = period / 4.0;
                let rate_back = f64::from(cfg.moments.spin_back_rate);
                let spin = moment.spin_back;
                let pos = move |x: f64| -> f64 {
                    if spin {
                        if x < q {
                            x + (rate_back - 1.0) * x * x / (2.0 * q)
                        } else {
                            q + (rate_back - 1.0) * q / 2.0 + rate_back * (x - q)
                        }
                    } else {
                        x - x * x / (2.0 * len.max(1e-3))
                    }
                };
                (
                    Part {
                        track: a,
                        src: Box::new(move |u: f64| {
                            if u < -len {
                                Some(spec.outgoing_s + u)
                            } else {
                                Some(spec.outgoing_s - len + pos(u + len))
                            }
                        }),
                        gain: Box::new(move |u| {
                            if u < -len {
                                1.0
                            } else if u >= 0.0 {
                                0.0
                            } else if spin {
                                fall((u + len - q).max(0.0) / (len - q).max(1e-3))
                            } else {
                                (-u / len.max(1e-3) / 0.25).min(1.0)
                            }
                        }),
                        bands: Box::new(|_| OPEN),
                    },
                    lands(),
                    None,
                    (-len, 0.0),
                )
            }
            (TemplateKind::CutOnOne | TemplateKind::DropSwap, _) => {
                // A stops `cut_gap_beats` before the pivot (ADR 0033).
                let gap = f64::from(spec.params.cut_gap_beats) * period;
                (
                    Part {
                        track: a,
                        src: Box::new(native_a),
                        gain: Box::new(move |u| if u < -gap { 1.0 } else { 0.0 }),
                        bands: Box::new(|_| OPEN),
                    },
                    Part {
                        track: b,
                        src: Box::new(native_b),
                        gain: Box::new(|u| if u >= 0.0 { 1.0 } else { 0.0 }),
                        bands: Box::new(|_| OPEN),
                    },
                    None,
                    (-gap - spec.length_s, 0.0),
                )
            }
            (TemplateKind::EchoOut, _) => {
                let build = f64::from(spec.length_beats) * period;
                let played = echo_of(spec, a, cfg);
                let delay = played.delay_beats * period;
                let send = f64::from(tr.echo_send);
                let feedback = f64::from(played.feedback);
                // The echo: A's dry signal sent in from the start of the build (the send rising
                // to `echo_send` by the pivot), repeated every `delay`, each repeat `feedback`
                // quieter. Its repeats fill what A plays quietly before the pivot, and ring on
                // after it.
                let echo = Echo {
                    track: a,
                    outgoing_s: spec.outgoing_s,
                    build,
                    delay,
                    send,
                    feedback,
                    tail: played.tail_s,
                };
                (
                    Part {
                        track: a,
                        src: Box::new(native_a),
                        gain: Box::new(|u| {
                            if u < -ECHO_DRY_STOP_S {
                                1.0
                            } else if u < 0.0 {
                                -u / ECHO_DRY_STOP_S
                            } else {
                                0.0
                            }
                        }),
                        bands: Box::new(|_| OPEN),
                    },
                    Part {
                        track: b,
                        src: Box::new(native_b),
                        gain: Box::new(|u| if u >= 0.0 { 1.0 } else { 0.0 }),
                        bands: Box::new(|_| OPEN),
                    },
                    Some(Box::new(move |u| echo.power(u))),
                    (-build, played.tail_s),
                )
            }
            (TemplateKind::FilterFade, _) => {
                let len = spec.length_s;
                let mid = len / 2.0;
                let gb = move |u: f64| rise(u / mid.max(1e-3));
                // Compile's filters (ADR 0033): swept out, A's low-pass closes over the whole
                // length; swept in, B's high-pass opens over it; both, B's high-pass opens over
                // it while A's low-pass closes over its second half. The low band hands over
                // just before the midpoint. A resonance's peak is not modelled (it sits at the
                // moving cutoff, mostly in what the filter is taking away).
                let closed = f64::from(tr.filter_closed_hz);
                let b_hpf_from = f64::from(tr.quick_blend_hpf_hz);
                let swept = filter_of(spec, b).swept;
                let swap = (tr.bass_swap_beats * period).min(len / 4.0);
                let bands_a = move |u: f64| {
                    let lpf = match swept {
                        FilterSweep::Outgoing => sweep(LPF_OPEN_HZ, closed, u / len.max(1e-3)),
                        FilterSweep::Both => {
                            sweep(LPF_OPEN_HZ, closed, (u - mid) / (len - mid).max(1e-3))
                        }
                        FilterSweep::Incoming => LPF_OPEN_HZ,
                    };
                    through(HPF_OPEN_HZ, lpf, ramp(1.0, 0.0, mid - swap, mid, u))
                };
                let bands_b = move |u: f64| {
                    let hpf = match swept {
                        FilterSweep::Outgoing => HPF_OPEN_HZ,
                        _ => sweep(b_hpf_from, HPF_OPEN_HZ, u / len.max(1e-3)),
                    };
                    through(hpf, LPF_OPEN_HZ, ramp(0.0, 1.0, mid - swap, mid, u))
                };
                (
                    Part {
                        track: a,
                        src: Box::new(native_a),
                        gain: Box::new(move |u| {
                            if u < 0.0 {
                                return 1.0;
                            }
                            if u >= len {
                                return 0.0;
                            }
                            // Compile fades A over the second half whatever is swept.
                            let x = ((u - mid) / (len - mid).max(1e-3)).clamp(0.0, 1.0);
                            held(u, 0.0, len, fall(x), gb(u), spec.incoming_s + len)
                        }),
                        bands: Box::new(bands_a),
                    },
                    Part {
                        track: b,
                        src: Box::new(native_b),
                        gain: Box::new(move |u| if u < 0.0 { 0.0 } else { gb(u) }),
                        bands: Box::new(bands_b),
                    },
                    None,
                    (0.0, len),
                )
            }
            (
                TemplateKind::PartSwap
                | TemplateKind::DrumsBridge
                | TemplateKind::AcapellaBridge
                | TemplateKind::MashupPassage,
                TempoPlan::Synced { beats_ratio, .. },
            ) => {
                // The parts change hands at compile's marks (TX-06); per-stem loudness is not
                // known here, so each part counts as a quarter of its song's power, and the
                // low end changes hands with the bass: at the middle, or (a drums bridge) at
                // the end.
                let a0 = spec.outgoing_bar.and_then(|bar| a.downbeat_index(bar))? as f64;
                let b0 = spec.incoming_bar.and_then(|bar| b.downbeat_index(bar))? as f64;
                let len = f64::from(spec.length_beats);
                let clock = beats?;
                let master = move |u: f64| clock.master(u);
                let b_src = move |u: f64| master(u).and_then(|m| b.beat_time(b0 + beats_ratio * m));
                let end_u = clock.u_of(len).unwrap_or(len * period);
                let h = crate::templates::Handover::of(a, spec.length_beats);
                let (bar, mut half, tq) = (h.bar, h.half, h.three_quarters);
                // A mashup passage moves its parts at its own marks, as compile does (TX-07).
                let marks = if spec.template == TemplateKind::MashupPassage {
                    let m = crate::templates::mashup_marks(
                        a,
                        b,
                        &spec.params,
                        (a0 as usize, b0 as usize, beats_ratio),
                    )?;
                    half = m.swap;
                    Some(m)
                } else {
                    None
                };
                let template = spec.template;
                let incoming = spec.params.acapella == Some(AcapellaDirection::Incoming);
                // The power of each song's parts still playing at master beat `m`.
                let shares = move |m: f64| -> (f64, f64) {
                    let up = |from: f64, to: f64| ramp(0.0, 1.0, from, to, m);
                    match (template, marks) {
                        (TemplateKind::MashupPassage, Some(k)) if incoming => (
                            // A's instrumental, its vocal out; B's vocal alone, then B's
                            // instrumental at the end.
                            0.75 * (1.0 - up(k.swap - 0.5, k.swap)),
                            0.25 * up(0.0, 0.25) + 0.75 * up(k.swap - 0.5, k.swap),
                        ),
                        (TemplateKind::MashupPassage, Some(k)) => (
                            // A's vocal to the end of its line; A's instrumental out at the
                            // swap, as B's rises over the first bar (its bass on the bar line).
                            0.25 * (1.0 - up((k.a_out - 0.25).max(k.swap), k.a_out))
                                + 0.75 * (1.0 - up(k.swap - 0.5, k.swap)),
                            0.5 * up(0.0, k.swap)
                                + 0.25 * up(k.swap - 0.5, k.swap)
                                + 0.25 * up(k.b_in - 1.0, k.b_in),
                        ),
                        (TemplateKind::PartSwap, _) => (
                            0.25 * (1.0 - up(0.0, bar))
                                + 0.25 * (1.0 - up(half - 0.5, half))
                                + 0.5 * (1.0 - up(tq - 1.0, tq)),
                            0.25 * up(0.0, bar)
                                + 0.25 * up(half - 0.5, half)
                                + 0.25 * up(tq - 1.0, tq)
                                + 0.25 * up(tq, tq + 1.0),
                        ),
                        (TemplateKind::DrumsBridge, _) => (
                            0.25 + 0.75 * (1.0 - up(half - 1.0, half)),
                            0.5 * up(half - 1.0, half) + 0.5 * up(len - 0.5, len),
                        ),
                        _ if incoming => (
                            0.75 * (1.0 - up(half - 1.0, half)),
                            0.25 * up(0.0, 1.0) + 0.75 * up(half - 1.0, half),
                        ),
                        _ => (
                            0.75 * (1.0 - up(half - 1.0, half)) + 0.25,
                            0.75 * up(half - 1.0, half) + 0.25 * up(len - 1.0, len),
                        ),
                    }
                };
                let (low_from, low_to) = if template == TemplateKind::DrumsBridge {
                    (len - 0.5, len)
                } else {
                    (half - 0.5, half)
                };
                let low = move |u: f64, to_b: bool| {
                    let m = master(u).unwrap_or(0.0);
                    let x = ramp(0.0, 1.0, low_from, low_to, m);
                    through(HPF_OPEN_HZ, LPF_OPEN_HZ, if to_b { x } else { 1.0 - x })
                };
                (
                    Part {
                        track: a,
                        src: Box::new(move |u| clock.a_src(u)),
                        gain: Box::new(move |u| match master(u) {
                            None => 1.0,
                            Some(m) if m < 0.0 => 1.0,
                            Some(m) if m >= len => 0.0,
                            Some(m) => shares(m).0.sqrt(),
                        }),
                        bands: Box::new(move |u| low(u, false)),
                    },
                    Part {
                        track: b,
                        src: Box::new(b_src),
                        gain: Box::new(move |u| match master(u) {
                            None => 0.0,
                            Some(m) if m < 0.0 => 0.0,
                            Some(m) if m >= len => 1.0,
                            Some(m) => shares(m).1.sqrt(),
                        }),
                        bands: Box::new(move |u| low(u, true)),
                    },
                    None,
                    (0.0, end_u),
                )
            }
            (
                TemplateKind::LoopIn,
                TempoPlan::Synced {
                    ramp_after_beats, ..
                },
            ) => {
                // The loop-in (TX-08) as compile writes it: B's entry bar again and again under
                // A, rising over its first bar without its low end; on the release B runs on
                // with its low end, A's goes, and A's fader falls over the release.
                let span = crate::templates::LoopSpan::of(a, spec)?;
                let a0 = spec.outgoing_bar.and_then(|bar| a.downbeat_index(bar))? as f64;
                let b0 = spec.incoming_bar.and_then(|bar| b.downbeat_index(bar))? as f64;
                let (looped, release, bar) = (span.looped, span.release, span.bar);
                let len = looped + release;
                let master = move |u: f64| a.beat_index_at(spec.outgoing_s + u).map(|j| j - a0);
                let b_src = move |u: f64| {
                    master(u)
                        .filter(|m| *m >= 0.0)
                        .and_then(|m| b.beat_time(b0 + span.b_offset(m)))
                };
                // With B's stems the loop is its drums alone: counted as a quarter of its
                // power (as the part-trading families count a part).
                let stems = b.has_stems();
                let level =
                    f64::from(crate::compile::loop_level(b, cfg)) * if stems { 0.5 } else { 1.0 };
                let gb = move |m: f64| -> f64 {
                    if m < 0.0 {
                        0.0
                    } else if m < bar {
                        level * rise(m / bar)
                    } else if m < looped - 1.0 {
                        level
                    } else if m < looped {
                        level + (1.0 - level) * (m - (looped - 1.0))
                    } else {
                        1.0
                    }
                };
                let before = a.level_db(spec.outgoing_s - 1.5);
                let after = b
                    .beat_time(b0 + span.b_offset(len))
                    .map_or(before, |t| b.level_db(t + 3.0));
                let quick_hpf = f64::from(tr.quick_blend_hpf_hz);
                let bands_a = move |u: f64| {
                    let Some(m) = master(u) else {
                        return OPEN;
                    };
                    through(
                        sweep(HPF_OPEN_HZ, quick_hpf, ((m - looped) / release).max(0.0)),
                        LPF_OPEN_HZ,
                        ramp(1.0, 0.0, looped - 1.0, looped, m),
                    )
                };
                let bands_b = move |u: f64| {
                    let m = master(u).unwrap_or(0.0);
                    through(
                        HPF_OPEN_HZ,
                        LPF_OPEN_HZ,
                        ramp(0.0, 1.0, looped - 1.0, looped, m),
                    )
                };
                let end_u = a
                    .beat_time(a0 + len + f64::from(ramp_after_beats))
                    .map_or(len * period, |t| t - spec.outgoing_s);
                (
                    Part {
                        track: a,
                        src: Box::new(native_a),
                        gain: Box::new(move |u| {
                            let Some(m) = master(u) else {
                                return 1.0;
                            };
                            if m < looped {
                                return 1.0;
                            }
                            if m >= len {
                                return 0.0;
                            }
                            let target = before + (after - before) * (m / len);
                            let fill = fill_gain(
                                a.level_db(spec.outgoing_s + u),
                                b_src(u).map_or(f64::NEG_INFINITY, |t| b.level_db(t)),
                                1.0,
                                target,
                            );
                            fall((m - looped) / release).max(fill)
                        }),
                        bands: Box::new(bands_a),
                    },
                    Part {
                        track: b,
                        src: Box::new(b_src),
                        gain: Box::new(move |u| master(u).map_or(0.0, gb)),
                        bands: Box::new(bands_b),
                    },
                    None,
                    (0.0, end_u),
                )
            }
            (
                TemplateKind::DoubleDrop,
                TempoPlan::Synced {
                    beats_ratio,
                    ramp_before_beats,
                    ramp_after_beats,
                },
            ) => {
                // Both drops from the pivot (TX-09): B at full with its bass, A at
                // `double_drop_level` without its low end, fading out over the last bar.
                let b0 = spec.incoming_bar.and_then(|bar| b.downbeat_index(bar))? as f64;
                let len = f64::from(spec.length_beats);
                let bpb = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1))).min(len);
                let level = f64::from(cfg.moments.double_drop_level);
                let clock = beats?;
                let master = move |u: f64| clock.master(u);
                let b_src = move |u: f64| master(u).and_then(|m| b.beat_time(b0 + beats_ratio * m));
                (
                    Part {
                        track: a,
                        src: Box::new(move |u| clock.a_src(u)),
                        gain: Box::new(move |u| match master(u) {
                            None => 1.0,
                            Some(m) if m < 0.0 => 1.0,
                            Some(m) if m >= len => 0.0,
                            Some(m) => level * fall((m - (len - bpb)).max(0.0) / bpb.max(1e-3)),
                        }),
                        bands: Box::new(move |u| {
                            let low = if master(u).is_some_and(|m| m >= 0.0) {
                                0.0
                            } else {
                                1.0
                            };
                            through(HPF_OPEN_HZ, LPF_OPEN_HZ, low)
                        }),
                    },
                    Part {
                        track: b,
                        src: Box::new(b_src),
                        gain: Box::new(move |u| match master(u) {
                            Some(m) if m >= 0.0 => 1.0,
                            _ => 0.0,
                        }),
                        bands: Box::new(|_| OPEN),
                    },
                    None,
                    (
                        clock.u_of(-f64::from(ramp_before_beats)).unwrap_or(0.0),
                        clock
                            .u_of(len + f64::from(ramp_after_beats))
                            .unwrap_or(len * period),
                    ),
                )
            }
            (
                _,
                TempoPlan::Synced {
                    beats_ratio,
                    ramp_before_beats,
                    ramp_after_beats,
                },
            ) => {
                // The clock gives the master beat at mix time `u`; A's and B's sources follow
                // the master beat.
                let clock = beats?;
                let b0 = spec.incoming_bar.and_then(|bar| b.downbeat_index(bar))? as f64;
                let len = f64::from(spec.length_beats);
                let master = move |u: f64| clock.master(u);
                let a_src = move |u: f64| clock.a_src(u);
                // A tease and recall's tease (TX-08): B's hook bars under A before the pivot.
                let tease = crate::templates::TeaseSpan::of(a, b, spec)
                    .filter(|_| spec.template == TemplateKind::TeaseRecall);
                let teased = move |m: f64| tease.filter(|t| m >= t.from && m < t.to);
                let b_src = move |u: f64| {
                    master(u).and_then(|m| match teased(m) {
                        Some(t) => b.beat_time(t.b_beat(m)),
                        None => b.beat_time(b0 + beats_ratio * m),
                    })
                };
                let (tease_level, tease_fade) = (f64::from(cfg.tease.level), cfg.tease.fade_beats);
                let end_u = clock.u_of(len).unwrap_or(len * period);
                let bpb = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1)));
                let quick = spec.template == TemplateKind::QuickBlend;
                let mid = if quick {
                    (len / 2.0).floor()
                } else {
                    ((len / 2.0) / bpb).floor().max(1.0) * bpb
                };
                // Where the bass swaps (compile's rule): the first bar from the midpoint where
                // B carries the mix on its own, else the overlap's last beat.
                let b_after = b
                    .beat_time(b0 + beats_ratio * len)
                    .unwrap_or(spec.incoming_s + end_u);
                let before = a.level_db(spec.outgoing_s - 1.5);
                let after = b.level_db(b_after + 3.0);
                let level_b = |m: f64| {
                    b.beat_time(b0 + beats_ratio * m)
                        .map_or(f64::NEG_INFINITY, |t| b.level_db(t))
                };
                let mut swap = len;
                if !quick {
                    let mut m = swap_from(spec, len, bpb);
                    while m < len {
                        let target = before + (after - before) * (m / len);
                        if level_b(m) >= target - FILL_TOLERANCE_LU {
                            swap = m;
                            break;
                        }
                        m += bpb;
                    }
                }
                let swap_len = tr.bass_swap_beats.clamp(0.0, swap);
                let blend = f64::from(tr.blend_incoming_level);
                let gb = move |m: f64| -> f64 {
                    if m < 0.0 {
                        0.0
                    } else if quick {
                        rise(m / mid.max(1.0))
                    } else if m < swap - swap_len {
                        blend * rise(m / (swap - swap_len).max(1.0))
                    } else if m < swap {
                        blend + (1.0 - blend) * (m - (swap - swap_len)) / swap_len.max(1e-3)
                    } else {
                        1.0
                    }
                };
                // What compile counts as B carrying the mix when it holds A up.
                let carrying = move |m: f64| -> f64 { if quick || m >= swap { 1.0 } else { 0.0 } };
                // Compile's EQ and filter: a quick blend sweeps A's high-pass up over the
                // overlap and swaps the low band in the beat before the midpoint; a blend swaps
                // it over the `bass_swap_beats` before the swap.
                let quick_hpf = f64::from(tr.quick_blend_hpf_hz);
                let bands_a = move |u: f64| {
                    let Some(m) = master(u) else {
                        return OPEN;
                    };
                    if quick {
                        through(
                            sweep(HPF_OPEN_HZ, quick_hpf, m / len.max(1.0)),
                            LPF_OPEN_HZ,
                            ramp(1.0, 0.0, mid - 1.0, mid, m),
                        )
                    } else {
                        through(
                            HPF_OPEN_HZ,
                            LPF_OPEN_HZ,
                            ramp(1.0, 0.0, swap - swap_len, swap, m),
                        )
                    }
                };
                let bands_b = move |u: f64| {
                    let m = master(u).unwrap_or(0.0);
                    if teased(m).is_some() {
                        return through(HPF_OPEN_HZ, LPF_OPEN_HZ, 0.0);
                    }
                    let low = if quick {
                        ramp(0.0, 1.0, mid - 1.0, mid, m)
                    } else {
                        ramp(0.0, 1.0, swap - swap_len, swap, m)
                    };
                    through(HPF_OPEN_HZ, LPF_OPEN_HZ, low)
                };
                (
                    Part {
                        track: a,
                        src: Box::new(a_src),
                        gain: Box::new(move |u| {
                            let Some(m) = master(u) else {
                                return 1.0;
                            };
                            if m < mid {
                                return 1.0;
                            }
                            if m >= len {
                                return 0.0;
                            }
                            // Compile's points, a beat apart from the midpoint, joined by
                            // straight lines: the last beat falls to silence at the end.
                            let point = |k: f64| -> f64 {
                                if k >= len {
                                    return 0.0;
                                }
                                let x = (k - mid) / (len - mid).max(1.0);
                                let target = before + (after - before) * (k / len);
                                let level =
                                    |t: Option<f64>| t.map_or(f64::NEG_INFINITY, |t| a.level_db(t));
                                let fill = fill_gain(
                                    level(a.beat_time(clock.a0 + k)),
                                    b.beat_time(b0 + beats_ratio * k)
                                        .map_or(f64::NEG_INFINITY, |t| b.level_db(t)),
                                    carrying(k),
                                    target,
                                );
                                fall(x).max(fill)
                            };
                            let k = mid + (m - mid).floor();
                            let f = m - k;
                            point(k) * (1.0 - f) + point(k + 1.0) * f
                        }),
                        bands: Box::new(bands_a),
                    },
                    Part {
                        track: b,
                        src: Box::new(b_src),
                        gain: Box::new(move |u| {
                            master(u).map_or(0.0, |m| match teased(m) {
                                Some(t) => t.gain(m, tease_level, tease_fade),
                                None => gb(m),
                            })
                        }),
                        bands: Box::new(bands_b),
                    },
                    None,
                    // The transition runs from the tempo ramp's start (or its tease) to its
                    // end.
                    (
                        clock
                            .u_of(-f64::from(ramp_before_beats).max(tease.map_or(0.0, |t| -t.from)))
                            .unwrap_or(0.0),
                        clock
                            .u_of(len + f64::from(ramp_after_beats))
                            .unwrap_or(end_u),
                    ),
                )
            }
            _ => {
                // Plain crossfade (and any other native fade): equal power over the length.
                let len = spec.length_s;
                (
                    Part {
                        track: a,
                        src: Box::new(native_a),
                        gain: Box::new(move |u| {
                            if u < 0.0 {
                                1.0
                            } else if u >= len {
                                0.0
                            } else {
                                held(
                                    u,
                                    0.0,
                                    len,
                                    fall(u / len.max(1e-3)),
                                    rise(u / len.max(1e-3)),
                                    spec.incoming_s + len,
                                )
                            }
                        }),
                        bands: Box::new(|_| OPEN),
                    },
                    Part {
                        track: b,
                        src: Box::new(native_b),
                        gain: Box::new(move |u| {
                            if u < 0.0 {
                                0.0
                            } else {
                                rise(u / len.max(1e-3))
                            }
                        }),
                        bands: Box::new(|_| OPEN),
                    },
                    None,
                    (0.0, len),
                )
            }
        };
    // The mix's momentary loudness from before S2's span to after it.
    // One step earlier than the audit's window: the audit samples on the output's 0.1 s grid,
    // these samples sit anywhere against it, and a song's own stop just before the window
    // would otherwise fall between them (TX-01).
    let (from, to) = (window.0 - JUMP_BEFORE_S - STEP_S, window.1 + JUMP_AFTER_S);
    let n = ((to - from) / STEP_S).round() as usize + 1;
    let mut curve_a = Vec::with_capacity(n);
    let mut curve_b = Vec::with_capacity(n);
    let mix: Vec<(f64, f64)> = (0..n)
        .map(|k| {
            let u = from + k as f64 * STEP_S;
            let (pa, pb) = (part_a.power(u), part_b.power(u));
            let echo = extra.as_ref().map_or(0.0, |e| e(u));
            curve_a.push(db(pa + echo));
            curve_b.push(db(pb));
            (u, db(pa + pb + echo))
        })
        .collect();
    let inside: Vec<f64> = mix
        .iter()
        .filter(|(u, _)| *u >= window.0 - STEP_S / 2.0 && *u <= window.1 + STEP_S / 2.0)
        .map(|(_, v)| *v)
        .collect();
    let w = (HOLE_WINDOW_S / STEP_S).round() as usize;
    let lowest = if inside.len() <= w {
        power_mean(&inside)
    } else {
        inside
            .windows(w)
            .map(power_mean)
            .fold(f64::INFINITY, f64::min)
    };
    let levels: Vec<f64> = mix.iter().map(|(_, v)| *v).collect();
    // A tease keeps the voices apart by construction (TX-08: B's vocal is out, or A or the
    // teased bars are silent); S6 and S11 are judged from the real transition's start.
    let vocal_window = match (spec.template, spec.tempo) {
        (
            TemplateKind::TeaseRecall,
            TempoPlan::Synced {
                ramp_before_beats, ..
            },
        ) => (
            spec.outgoing_bar
                .and_then(|bar| a.downbeat_index(bar))
                .and_then(|a0| a.beat_time(a0 as f64 - f64::from(ramp_before_beats)))
                .map_or(window.0, |t| t - spec.outgoing_s),
            window.1,
        ),
        _ => window,
    };
    // S2 counts the rise beyond what the songs do on their own next to the transition: A over
    // an equally long stretch before it, B after it (a tease's stretch is the real
    // transition's: before a long tease, as long again would reach back into A's own entry).
    let span = to - (vocal_window.0 - JUMP_BEFORE_S - STEP_S);
    let n_own = (span / STEP_S).round() as usize + 1;
    let own = |part: &Part<'_>, lo: f64| -> Vec<f64> {
        (0..n_own)
            .map(|k| {
                let u = lo + k as f64 * STEP_S + STEP_S;
                (part.src)(u)
                    .and_then(|t| part.track.momentary_db(t))
                    .unwrap_or(FLOOR_DB)
            })
            .collect()
    };
    let own_jump = largest_rise(&own(&part_a, from - span)).max(largest_rise(&own(&part_b, to)));
    let rise = largest_rise_touching(&mix, window.0, window.1 + METER_WINDOW_S);
    let jump_db = (rise - own_jump).max(0.0);
    // S5 over the transition, as the audit counts it: 0.1 s steps where both basses sound.
    let clash_steps = mix
        .iter()
        .filter(|(u, _)| *u >= window.0 - STEP_S / 2.0 && *u <= window.1 + STEP_S / 2.0)
        .filter(|(u, _)| {
            part_a.bass_db(*u).is_some_and(|x| x >= BASS_CLASH_DB)
                && part_b.bass_db(*u).is_some_and(|x| x >= BASS_CLASH_DB)
        })
        .count();
    // What the audit's key-clash gate counts: time both songs sound within 15 dB of their
    // bodies.
    let audible_steps = mix
        .iter()
        .zip(curve_a.iter().zip(&curve_b))
        .filter(|((u, _), _)| *u >= window.0 - STEP_S / 2.0 && *u <= window.1 + STEP_S / 2.0)
        .filter(|(_, (la, lb))| **la >= body_a - AUDIBLE_DB && **lb >= body_b - AUDIBLE_DB)
        .count();
    let (vocal_clash_bars, vocal_cut) = vocals(
        &part_a,
        &part_b,
        (&curve_a, &curve_b),
        (body_a, body_b),
        (from, vocal_window),
        period,
        // An outgoing mashup passage echoes A's vocal out at the end of its line (TX-07).
        spec.template == TemplateKind::EchoOut
            || (spec.template == TemplateKind::MashupPassage
                && spec.params.acapella == Some(AcapellaDirection::Outgoing)),
    );
    // With both songs' stems, the techniques that move parts keep the vocals apart by their
    // lanes, and a drums bridge lets the pitched parts meet only over its two-beat handover
    // (TX-06).
    let stems = a.has_stems() && b.has_stems();
    let (vocal_clash_bars, both_audible_s) = match spec.template {
        TemplateKind::PartSwap
        | TemplateKind::AcapellaBridge
        | TemplateKind::VocalSafeBlend
        | TemplateKind::MashupPassage
            if stems =>
        {
            (vocal_clash_bars.map(|_| 0.0), audible_steps as f64 * STEP_S)
        }
        TemplateKind::DrumsBridge if stems => (
            vocal_clash_bars.map(|_| 0.0),
            (audible_steps as f64 * STEP_S).min(2.0 * period),
        ),
        _ => (vocal_clash_bars, audible_steps as f64 * STEP_S),
    };
    Some(Prediction {
        hole_lu: body_a.min(body_b) - lowest,
        jump_db,
        bass_clash_beats: clash_steps as f64 * STEP_S / period.max(1e-3),
        both_audible_s,
        vocal_clash_bars,
        vocal_cut,
        from_s: from,
        step_s: STEP_S,
        mix: levels,
        a: curve_a,
        b: curve_b,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_rise_is_over_half_a_second() {
        // 0.1 s steps: a 10 dB step shows as a 10 dB rise 5 steps apart.
        let mut v = vec![-20.0; 10];
        v.extend(vec![-10.0; 10]);
        assert!((largest_rise(&v) - 10.0).abs() < 1e-9);
        assert_eq!(largest_rise(&[-20.0, -10.0]), 0.0);
    }

    #[test]
    fn power_means_weigh_the_loud_parts() {
        // Two values 10 dB apart: the mean power sits 2.6 dB below the louder one.
        let m = power_mean(&[-10.0, -20.0]);
        assert!((m - (-12.596)).abs() < 1e-3, "{m}");
        assert_eq!(power_mean(&[]), FLOOR_DB);
    }

    #[test]
    fn filters_and_the_low_band_take_their_bands_out() {
        // Open filters keep nearly everything (the open low-pass at 20 kHz takes a few
        // percent off the top of the high band).
        let open = through(HPF_OPEN_HZ, LPF_OPEN_HZ, 1.0);
        assert!(
            open[0] > 0.95 && open[1] > 0.95 && open[2] > 0.9,
            "{open:?}"
        );
        // The low band killed: only it goes.
        let killed = through(HPF_OPEN_HZ, LPF_OPEN_HZ, 0.0);
        assert_eq!(killed[0], 0.0);
        assert!(killed[1] > 0.95);
        // A low-pass at 300 Hz keeps the low band and takes most of the rest.
        let lp = through(HPF_OPEN_HZ, 300.0, 1.0);
        assert!(lp[0] > 0.9 && lp[1] < 0.3 && lp[2] < 1e-3, "{lp:?}");
        // A high-pass at 1 kHz takes the low band out.
        let hp = through(1_000.0, LPF_OPEN_HZ, 1.0);
        assert!(hp[0] < 1e-3 && hp[2] > 0.9, "{hp:?}");
    }

    #[test]
    fn sweeps_are_geometric_and_ramps_hold_outside() {
        assert!((sweep(20.0, 2_000.0, 0.5) - 200.0).abs() < 1e-9);
        assert_eq!(sweep(20.0, 2_000.0, 2.0), 2_000.0);
        assert_eq!(ramp(1.0, 0.0, 4.0, 8.0, 2.0), 1.0);
        assert_eq!(ramp(1.0, 0.0, 4.0, 8.0, 6.0), 0.5);
        assert_eq!(ramp(1.0, 0.0, 4.0, 8.0, 9.0), 0.0);
    }

    #[test]
    fn equal_power_fades_keep_the_sum() {
        for k in 0..=10 {
            let x = f64::from(k) / 10.0;
            assert!((rise(x).powi(2) + fall(x).powi(2) - 1.0).abs() < 1e-12);
        }
    }
}
