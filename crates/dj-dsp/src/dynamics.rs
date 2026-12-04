//! Parameter smoothing, the echo and the master limiter.

use crate::filters::{BUTTERWORTH_Q, Biquad, Coefficients};

/// One-pole smoothing toward a target: reaches 98% of a step within the configured time, so no
/// automated change can click.
#[derive(Clone, Copy, Debug)]
pub struct Smoother {
    value: f32,
    coeff: f32,
}

impl Smoother {
    /// A smoother starting at `value` that settles within `settle_ms`.
    pub fn new(value: f32, settle_ms: f64, sample_rate: f64) -> Self {
        // 98% after four time constants.
        let tau = (settle_ms / 1e3 / 4.0).max(1e-6);
        Self {
            value,
            coeff: (1.0 - (-1.0 / (tau * sample_rate)).exp()) as f32,
        }
    }

    /// Current value.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Jumps to `value` (only before audio flows).
    pub fn set(&mut self, value: f32) {
        self.value = value;
    }

    /// Smooths `targets` in place: each entry becomes the smoothed value at that sample.
    #[inline]
    pub fn run(&mut self, targets: &mut [f32]) {
        for t in targets.iter_mut() {
            self.value += (*t - self.value) * self.coeff;
            *t = self.value;
        }
    }
}

/// Release of the limiter inside a held echo loop, in milliseconds.
const HOLD_RELEASE_MS: f64 = 50.0;

/// Tempo-synced echo: a stereo delay line whose feedback path is band-limited, so repeats
/// darken and thin out like a DJ mixer's echo.
///
/// It can also **hold** (ADR 0025, EN-03): the input closes, the tail filters drop out of the
/// loop, the delay is read at a whole number of samples and the feedback rises to unity, so
/// what is in the line repeats unchanged, pass after pass (a DJ's "echo freeze" before a
/// drop). A gentle limiter inside the loop keeps it from ever growing past its ceiling.
#[derive(Clone, Debug)]
pub struct Echo {
    buffer: [Vec<f32>; 2],
    write: usize,
    tail_hp: [Biquad; 2],
    tail_lp: [Biquad; 2],
    hold_ceiling: f32,
    hold_release: f32,
    hold_env: f32,
}

/// What drives an [`Echo`] for one block, per sample.
#[derive(Clone, Copy, Debug)]
pub struct EchoParams<'a> {
    /// Send level into the line, 0..1.
    pub send: &'a [f32],
    /// Feedback, 0..1 (the timeline allows up to 0.99).
    pub feedback: &'a [f32],
    /// Delay in samples.
    pub delay_samples: &'a [f32],
    /// Hold, 0 (off) to 1 (input closed, loop at unity). `None`: never held.
    pub hold: Option<&'a [f32]>,
    /// Return level of the echo, 0..1. `None`: unity.
    pub ret: Option<&'a [f32]>,
}

impl Echo {
    /// An echo with up to `max_delay_samples` of delay. A held loop is kept at or under
    /// `hold_ceiling` (linear peak).
    pub fn new(
        max_delay_samples: usize,
        tail_hp_hz: f64,
        tail_lp_hz: f64,
        hold_ceiling: f32,
        sample_rate: f64,
    ) -> Self {
        let hp = Biquad::new(Coefficients::highpass(
            tail_hp_hz,
            BUTTERWORTH_Q,
            sample_rate,
        ));
        let lp = Biquad::new(Coefficients::lowpass(
            tail_lp_hz,
            BUTTERWORTH_Q,
            sample_rate,
        ));
        Self {
            buffer: [
                vec![0.0; max_delay_samples + 2],
                vec![0.0; max_delay_samples + 2],
            ],
            write: 0,
            tail_hp: [hp; 2],
            tail_lp: [lp; 2],
            hold_ceiling: hold_ceiling.max(1e-6),
            hold_release: (-1.0 / (HOLD_RELEASE_MS / 1e3 * sample_rate)).exp() as f32,
            hold_env: 0.0,
        }
    }

    /// Clears the delay line.
    pub fn reset(&mut self) {
        for b in &mut self.buffer {
            b.fill(0.0);
        }
        for f in self.tail_hp.iter_mut().chain(self.tail_lp.iter_mut()) {
            f.reset();
        }
        self.hold_env = 0.0;
    }

    /// Feeds `input * send` into the line and adds the delayed signal into `out` (wet only).
    pub fn process(
        &mut self,
        in_l: &[f32],
        in_r: &[f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
        p: &EchoParams<'_>,
    ) {
        let len = self.buffer[0].len();
        for i in 0..in_l.len() {
            let h = p.hold.map_or(0.0, |h| h[i].clamp(0.0, 1.0));
            let mut delay = f64::from(p.delay_samples[i]).clamp(1.0, (len - 2) as f64);
            if h > 0.0 {
                // Held, the loop is read at a whole number of samples: interpolating would
                // dull it a little more on every pass.
                delay += (delay.round() - delay) * f64::from(h);
            }
            let read = self.write as f64 + len as f64 - delay;
            let i0 = read.floor() as usize % len;
            let i1 = (i0 + 1) % len;
            let frac = (read - read.floor()) as f32;
            let mut delayed = [0.0f32; 2];
            let mut tail = [0.0f32; 2];
            for ch in 0..2 {
                let b = &self.buffer[ch];
                delayed[ch] = b[i0] + (b[i1] - b[i0]) * frac;
                tail[ch] =
                    self.tail_lp[ch].tick(self.tail_hp[ch].tick(f64::from(delayed[ch]))) as f32;
            }
            let input = [in_l[i], in_r[i]];
            if h > 0.0 {
                let fb = p.feedback[i] + (1.0 - p.feedback[i]) * h;
                let looped = [0, 1].map(|ch| (tail[ch] * (1.0 - h) + delayed[ch] * h) * fb);
                let peak = looped[0].abs().max(looped[1].abs());
                self.hold_env = peak.max(self.hold_env * self.hold_release);
                let limit = if self.hold_env > self.hold_ceiling {
                    self.hold_ceiling / self.hold_env
                } else {
                    1.0
                };
                for ch in 0..2 {
                    self.buffer[ch][self.write] =
                        input[ch] * p.send[i] * (1.0 - h) + looped[ch] * limit;
                }
            } else {
                self.hold_env = 0.0;
                for ch in 0..2 {
                    self.buffer[ch][self.write] = input[ch] * p.send[i] + tail[ch] * p.feedback[i];
                }
            }
            let ret = p.ret.map_or(1.0, |r| r[i]);
            if p.ret.is_some() {
                out_l[i] += delayed[0] * ret;
                out_r[i] += delayed[1] * ret;
            } else {
                out_l[i] += delayed[0];
                out_r[i] += delayed[1];
            }
            self.write = (self.write + 1) % len;
        }
    }
}

/// Polyphase interpolation filter for true-peak estimation (4x oversampling, 12 taps per
/// phase, Hann-windowed sinc).
#[derive(Clone, Debug)]
struct TruePeak {
    phases: [[f32; TAPS]; 3],
}

const TAPS: usize = 12;

impl TruePeak {
    fn new() -> Self {
        let mut phases = [[0.0f32; TAPS]; 3];
        for (p, phase) in phases.iter_mut().enumerate() {
            let frac = (p + 1) as f64 / 4.0;
            for (k, tap) in phase.iter_mut().enumerate() {
                // Tap k multiplies x[n - k]; the interpolated point lies at n - (TAPS/2 - 1) + frac.
                let t = (TAPS / 2) as f64 - 1.0 + frac - k as f64;
                let sinc = if t.abs() < 1e-9 {
                    1.0
                } else {
                    (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t)
                };
                let w = 0.5 + 0.5 * (std::f64::consts::PI * t / (TAPS as f64 / 2.0 + 0.5)).cos();
                *tap = (sinc * w) as f32;
            }
        }
        Self { phases }
    }

    /// Largest magnitude among `history[TAPS/2 - 1]` and the three interpolated points after
    /// it. `history[k]` is the sample `k` steps back.
    #[inline]
    fn peak(&self, history: &[f32; TAPS]) -> f32 {
        let mut m = history[TAPS / 2 - 1].abs();
        for phase in &self.phases {
            let v: f32 = phase.iter().zip(history).map(|(a, b)| a * b).sum();
            m = m.max(v.abs());
        }
        m
    }
}

/// Look-ahead true-peak limiter for the master bus.
///
/// Per sample, the gain needed to keep the (4x interpolated) peak under the ceiling is computed;
/// its minimum over the look-ahead window, averaged over the previous look-ahead window, is the
/// applied gain. That average is below the required gain whenever a peak passes, so the output
/// never exceeds the ceiling; gain then recovers with the release time.
#[derive(Clone, Debug)]
pub struct Limiter {
    ceiling: f32,
    lookahead: usize,
    delay: [Vec<f32>; 2],
    history: [[f32; TAPS]; 2],
    tp: TruePeak,
    /// Required gains for the window ahead (ring of `lookahead + 1`).
    required: Vec<f32>,
    /// Windowed minima for the smoothing average (ring of `lookahead`).
    minima: Vec<f32>,
    minima_sum: f64,
    pos: usize,
    release_coeff: f32,
    gain: f32,
    min_gain: f32,
}

impl Limiter {
    /// A limiter with a true-peak ceiling in dBTP, look-ahead and release in milliseconds.
    /// The internal ceiling sits `margin_db` lower to absorb interpolation error.
    pub fn new(
        ceiling_dbtp: f64,
        margin_db: f64,
        lookahead_ms: f64,
        release_ms: f64,
        sample_rate: f64,
    ) -> Self {
        let lookahead = ((lookahead_ms / 1e3 * sample_rate).round() as usize).max(TAPS);
        Self {
            ceiling: 10f64.powf((ceiling_dbtp - margin_db) / 20.0) as f32,
            lookahead,
            delay: [vec![0.0; lookahead + TAPS], vec![0.0; lookahead + TAPS]],
            history: [[0.0; TAPS]; 2],
            tp: TruePeak::new(),
            required: vec![1.0; lookahead + 1],
            minima: vec![1.0; lookahead],
            minima_sum: lookahead as f64,
            pos: 0,
            release_coeff: (1.0 - (-1.0 / (release_ms / 1e3 * sample_rate)).exp()) as f32,
            gain: 1.0,
            min_gain: 1.0,
        }
    }

    /// Latency in samples.
    pub fn latency(&self) -> usize {
        self.lookahead + TAPS / 2 - 1
    }

    /// Smallest gain applied since the last call (for gain-reduction metering).
    pub fn take_min_gain(&mut self) -> f32 {
        std::mem::replace(&mut self.min_gain, 1.0)
    }

    /// Limits `left` and `right` in place (output is delayed by [`Limiter::latency`]).
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let dlen = self.delay[0].len();
        let rlen = self.required.len();
        let mlen = self.minima.len();
        for i in 0..left.len() {
            let mut peak = 0.0f32;
            for (ch, x) in [left[i], right[i]].into_iter().enumerate() {
                let h = &mut self.history[ch];
                h.copy_within(0..TAPS - 1, 1);
                h[0] = x;
                peak = peak.max(self.tp.peak(h));
                self.delay[ch][self.pos % dlen] = x;
            }
            let need = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };
            self.required[self.pos % rlen] = need;
            // Minimum over the look-ahead window (small window: direct scan is cheap enough
            // and allocation-free).
            let window_min = self.required.iter().copied().fold(1.0f32, f32::min);
            let slot = self.pos % mlen;
            self.minima_sum += f64::from(window_min) - f64::from(self.minima[slot]);
            self.minima[slot] = window_min;
            let target = ((self.minima_sum / mlen as f64) as f32).min(1.0);
            self.gain = if target < self.gain {
                target
            } else {
                self.gain + (target - self.gain) * self.release_coeff
            };
            self.min_gain = self.min_gain.min(self.gain);
            // Output the sample that entered `latency` samples ago.
            let out = (self.pos + dlen - (self.lookahead + TAPS / 2 - 1)) % dlen;
            left[i] = self.delay[0][out] * self.gain;
            right[i] = self.delay[1][out] * self.gain;
            self.pos += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoother_settles_within_its_time() {
        let sr = 48_000.0;
        let mut s = Smoother::new(0.0, 5.0, sr);
        let mut buf = vec![1.0f32; 240];
        s.run(&mut buf);
        assert!(buf[239] > 0.97, "{}", buf[239]);
        assert!(buf.windows(2).all(|w| w[1] >= w[0]));
    }

    #[test]
    fn echo_repeats_at_the_delay() {
        let sr = 48_000.0;
        let mut e = Echo::new(48_000, 20.0, 20_000.0, 1.0, sr);
        let n = 4_800;
        let mut input = vec![0.0f32; n];
        input[100] = 1.0;
        let (mut ol, mut or) = (vec![0.0f32; n], vec![0.0f32; n]);
        let ones = vec![1.0f32; n];
        let zeros = vec![0.0f32; n];
        let delay = vec![1_000.0f32; n];
        e.process(
            &input,
            &input,
            &mut ol,
            &mut or,
            &EchoParams {
                send: &ones,
                feedback: &zeros,
                delay_samples: &delay,
                hold: None,
                ret: None,
            },
        );
        let peak = ol
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        assert_eq!(peak, 1_100);
    }

    /// A bar (here half a second) sent into the echo, then held: `passes` passes of it.
    fn held_passes(amp: f32, ceiling: f32, passes: usize) -> (Vec<f32>, usize) {
        let sr = 48_000.0;
        let delay = 24_000.4f32;
        let bar = 24_000usize;
        let n = bar * (passes + 2);
        let mut e = Echo::new(48_000, 300.0, 6_000.0, ceiling, sr);
        // A decaying chord with a little noise: something the tail filters would change.
        let input: Vec<f32> = (0..n)
            .map(|i| {
                if i >= bar {
                    return 0.0;
                }
                let t = i as f64 / sr;
                let v = (2.0 * std::f64::consts::PI * 110.0 * t).sin()
                    + 0.5 * (2.0 * std::f64::consts::PI * 2_750.0 * t).sin()
                    + 0.3 * (((i as u64).wrapping_mul(2_654_435_761) % 1_000) as f64 / 500.0 - 1.0);
                (f64::from(amp) * 0.5 * v * (-2.0 * t).exp()) as f32
            })
            .collect();
        let send: Vec<f32> = (0..n).map(|i| if i < bar { 1.0 } else { 0.0 }).collect();
        let feedback = vec![0.6f32; n];
        let delays = vec![delay; n];
        // The hold rises over 5 ms at the bar's end.
        let ramp = 240.0;
        let hold: Vec<f32> = (0..n)
            .map(|i| ((i as f64 - bar as f64) / ramp).clamp(0.0, 1.0) as f32)
            .collect();
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        for k in (0..n).step_by(128) {
            let end = (k + 128).min(n);
            e.process(
                &input[k..end],
                &input[k..end],
                &mut l[k..end],
                &mut r[k..end],
                &EchoParams {
                    send: &send[k..end],
                    feedback: &feedback[k..end],
                    delay_samples: &delays[k..end],
                    hold: Some(&hold[k..end]),
                    ret: None,
                },
            );
        }
        (l, bar)
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64).sqrt()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    #[test]
    fn a_held_bar_repeats_unchanged_and_never_grows() {
        let (out, bar) = held_passes(1.0, 1.0, 8);
        // Pass k plays from bar * (k + 1) (the delay is 24,000.4 samples, held at 24,000).
        let pass = |k: usize| &out[bar * (k + 1) + 300..bar * (k + 2)];
        let (first_rms, first_peak) = (rms(pass(0)), peak(pass(0)));
        for k in 1..8 {
            let db = 20.0 * (rms(pass(k)) / first_rms).log10();
            println!(
                "held pass {}: {db:+.3} dB, peak {:.4} (first {first_peak:.4})",
                k + 1,
                peak(pass(k))
            );
            assert!(db.abs() < 1.0, "pass {}: {db}", k + 1);
            assert!(peak(pass(k)) <= first_peak + 1e-6, "pass {}", k + 1);
        }
    }

    #[test]
    fn a_held_loop_above_its_ceiling_is_brought_under_it() {
        let (out, bar) = held_passes(4.0, 1.0, 6);
        let first = peak(&out[bar..2 * bar]);
        assert!(first > 1.5, "{first}");
        for k in 1..6 {
            let p = peak(&out[bar * (k + 1)..bar * (k + 2)]);
            println!("loud held pass {}: peak {p:.4}", k + 1);
            assert!(p <= 1.0 + 1e-4, "pass {}: {p}", k + 1);
        }
    }
}
