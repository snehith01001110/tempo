//! Predicting how a transition will sound before choosing it (M8, TR-09).
//!
//! From the two songs' momentary loudness (the analysis measures it every 0.1 s) and the
//! technique's gain automation, the mix's momentary loudness through the transition, and from
//! it the scorecard's S1 (hole) and S2 (jump) with the audit's own definitions (ADR 0022). The
//! automation follows `compile.rs`, including how it holds the outgoing song up while the
//! incoming one is too quiet to carry the mix; filters and EQ are left out (they only lower
//! the level, so holes are predicted no deeper than they are, which S15 checks).

use dj_core::config::PlannerConfig;
use dj_core::transition::{TemplateKind, TempoPlan, TransitionSpec};

use crate::compile::{ECHO_DRY_STOP_S, FILL_TOLERANCE_LU, fill_gain};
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

/// What a transition is predicted to do to the mix's loudness.
#[derive(Clone, Debug, PartialEq)]
pub struct Prediction {
    /// S1: the mix's quietest 1.5 s inside the transition below the quieter body level, LU.
    pub hole_lu: f64,
    /// S2: the largest rise over half a second around the transition beyond the songs' own
    /// nearby, dB.
    pub jump_db: f64,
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

/// One song's part: where its source is at mix time `u` (seconds from the pivot), and its
/// fader.
struct Part<'a> {
    track: &'a Prepared,
    src: Box<dyn Fn(f64) -> Option<f64> + 'a>,
    gain: Box<dyn Fn(f64) -> f64 + 'a>,
}

impl Part<'_> {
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
                    .block_db(src)
                    .map(|l| g * g * 10f64.powf(l / 10.0))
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
        g2 * 10f64.powf(level / 10.0)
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
}

impl Echo<'_> {
    /// Repeats sounding in the momentary sample at `u` (the 400 ms ending one step later).
    fn power(&self, u: f64) -> f64 {
        let end = u + STEP_S;
        let mut p = 0.0;
        for n in 1..=MAX_REPEATS {
            let x = end - f64::from(n) * self.delay;
            if x < -self.build || x >= 0.0 {
                continue;
            }
            let send = self.send * ((x + self.build) / self.build.max(1e-3)).clamp(0.0, 1.0);
            let Some(level) = self.track.momentary_db(self.outgoing_s + x) else {
                continue;
            };
            let g = send * self.feedback.powi(n as i32 - 1);
            p += g * g * 10f64.powf(level / 10.0);
        }
        p
    }
}

/// Repeats of an echo worth counting (each `echo_feedback` quieter).
const MAX_REPEATS: u32 = 12;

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
    let (part_a, part_b, extra, window): (Part<'_>, Part<'_>, Option<Echo<'_>>, (f64, f64)) =
        match (spec.template, spec.tempo) {
            (TemplateKind::CutOnOne, _) => (
                Part {
                    track: a,
                    src: Box::new(native_a),
                    gain: Box::new(|u| if u < 0.0 { 1.0 } else { 0.0 }),
                },
                Part {
                    track: b,
                    src: Box::new(native_b),
                    gain: Box::new(|u| if u >= 0.0 { 1.0 } else { 0.0 }),
                },
                None,
                (-spec.length_s, 0.0),
            ),
            (TemplateKind::EchoOut, _) => {
                let build = f64::from(spec.length_beats) * period;
                let delay = tr.echo_delay_beats * period;
                let send = f64::from(tr.echo_send);
                let feedback = f64::from(tr.echo_feedback);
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
                    },
                    Part {
                        track: b,
                        src: Box::new(native_b),
                        gain: Box::new(|u| if u >= 0.0 { 1.0 } else { 0.0 }),
                    },
                    Some(echo),
                    (-build, tr.echo_tail_s),
                )
            }
            (TemplateKind::FilterFade, _) => {
                let len = spec.length_s;
                let mid = len / 2.0;
                let gb = move |u: f64| rise(u / mid.max(1e-3));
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
                            let from = if b.beatless_until(spec.incoming_s).is_some() {
                                0.0
                            } else {
                                mid
                            };
                            let x = ((u - from) / (len - from).max(1e-3)).clamp(0.0, 1.0);
                            held(u, 0.0, len, fall(x), gb(u), spec.incoming_s + len)
                        }),
                    },
                    Part {
                        track: b,
                        src: Box::new(native_b),
                        gain: Box::new(move |u| if u < 0.0 { 0.0 } else { gb(u) }),
                    },
                    None,
                    (0.0, len),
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
                // A plays near its own speed around the pivot: its beat index gives the master
                // beat at mix time `u`, and B's source follows the master beat.
                let a0 = spec.outgoing_bar.and_then(|bar| a.downbeat_index(bar))? as f64;
                let b0 = spec.incoming_bar.and_then(|bar| b.downbeat_index(bar))? as f64;
                let len = f64::from(spec.length_beats);
                let master = move |u: f64| a.beat_index_at(spec.outgoing_s + u).map(|j| j - a0);
                let b_src = move |u: f64| master(u).and_then(|m| b.beat_time(b0 + beats_ratio * m));
                let end_u = a
                    .beat_time(a0 + len)
                    .map_or(len * period, |t| t - spec.outgoing_s);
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
                    let mut m = mid;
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
                (
                    Part {
                        track: a,
                        src: Box::new(native_a),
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
                            let x = (m - mid) / (len - mid).max(1.0);
                            let target = before + (after - before) * (m / len);
                            let fill = fill_gain(
                                a.level_db(spec.outgoing_s + u),
                                b_src(u).map_or(f64::NEG_INFINITY, |t| b.level_db(t)),
                                carrying(m),
                                target,
                            );
                            fall(x).max(fill)
                        }),
                    },
                    Part {
                        track: b,
                        src: Box::new(b_src),
                        gain: Box::new(move |u| master(u).map_or(0.0, gb)),
                    },
                    None,
                    // The transition runs from the tempo ramp's start to its end.
                    (
                        a.beat_time(a0 - f64::from(ramp_before_beats))
                            .map_or(0.0, |t| t - spec.outgoing_s),
                        a.beat_time(a0 + len + f64::from(ramp_after_beats))
                            .map_or(end_u, |t| t - spec.outgoing_s),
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
                    },
                    None,
                    (0.0, len),
                )
            }
        };
    // The mix's momentary loudness from before S2's span to after it.
    let (from, to) = (window.0 - JUMP_BEFORE_S, window.1 + JUMP_AFTER_S);
    let n = ((to - from) / STEP_S).round() as usize + 1;
    let mut curve_a = Vec::with_capacity(n);
    let mut curve_b = Vec::with_capacity(n);
    let mix: Vec<(f64, f64)> = (0..n)
        .map(|k| {
            let u = from + k as f64 * STEP_S;
            let (pa, pb) = (part_a.power(u), part_b.power(u));
            let echo = extra.as_ref().map_or(0.0, |e| e.power(u));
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
    // S2 counts the rise beyond what the songs do on their own next to the transition: A over
    // an equally long stretch before it, B after it.
    let span = to - from;
    let own = |part: &Part<'_>, lo: f64| -> Vec<f64> {
        (0..n)
            .map(|k| {
                let u = lo + k as f64 * STEP_S + STEP_S;
                (part.src)(u)
                    .and_then(|t| part.track.momentary_db(t))
                    .unwrap_or(FLOOR_DB)
            })
            .collect()
    };
    let own_jump = largest_rise(&own(&part_a, from - span)).max(largest_rise(&own(&part_b, to)));
    let jump_db = (largest_rise(&levels) - own_jump).max(0.0);
    Some(Prediction {
        hole_lu: body_a.min(body_b) - lowest,
        jump_db,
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
    fn equal_power_fades_keep_the_sum() {
        for k in 0..=10 {
            let x = f64::from(k) / 10.0;
            assert!((rise(x).powi(2) + fall(x).powi(2) - 1.0).abs() < 1e-12);
        }
    }
}
