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

/// Tempo-synced echo: a stereo delay line whose feedback path is band-limited, so repeats
/// darken and thin out like a DJ mixer's echo.
#[derive(Clone, Debug)]
pub struct Echo {
    buffer: [Vec<f32>; 2],
    write: usize,
    tail_hp: [Biquad; 2],
    tail_lp: [Biquad; 2],
}

impl Echo {
    /// An echo with up to `max_delay_samples` of delay.
    pub fn new(
        max_delay_samples: usize,
        tail_hp_hz: f64,
        tail_lp_hz: f64,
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
    }

    /// Feeds `input * send` into the line and adds the delayed signal into `out` (wet only).
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        in_l: &[f32],
        in_r: &[f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
        send: &[f32],
        feedback: &[f32],
        delay_samples: &[f32],
    ) {
        let len = self.buffer[0].len();
        for i in 0..in_l.len() {
            let delay = f64::from(delay_samples[i]).clamp(1.0, (len - 2) as f64);
            let read = self.write as f64 + len as f64 - delay;
            let i0 = read.floor() as usize % len;
            let i1 = (i0 + 1) % len;
            let frac = (read - read.floor()) as f32;
            for ch in 0..2 {
                let b = &self.buffer[ch];
                let delayed = b[i0] + (b[i1] - b[i0]) * frac;
                let tail = self.tail_lp[ch].tick(self.tail_hp[ch].tick(f64::from(delayed))) as f32;
                let input = if ch == 0 { in_l[i] } else { in_r[i] };
                self.buffer[ch][self.write] = input * send[i] + tail * feedback[i];
                if ch == 0 {
                    out_l[i] += delayed;
                } else {
                    out_r[i] += delayed;
                }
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
        let mut e = Echo::new(48_000, 20.0, 20_000.0, sr);
        let n = 4_800;
        let mut input = vec![0.0f32; n];
        input[100] = 1.0;
        let (mut ol, mut or) = (vec![0.0f32; n], vec![0.0f32; n]);
        let ones = vec![1.0f32; n];
        let zeros = vec![0.0f32; n];
        let delay = vec![1_000.0f32; n];
        e.process(&input, &input, &mut ol, &mut or, &ones, &zeros, &delay);
        let peak = ol
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        assert_eq!(peak, 1_100);
    }
}
