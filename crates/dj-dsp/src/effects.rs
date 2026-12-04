//! The master-bus effects: a reverb every deck can send to, and the riser (ADR 0025, EN-03).

use std::f64::consts::PI;

use crate::filters::{BUTTERWORTH_Q, Biquad, Coefficients};

/// Delay lines of the reverb's feedback network.
const LINES: usize = 8;
/// Their lengths in milliseconds: spread between 30 and 75 ms, no two in a simple ratio, so
/// their echoes never line up into a flutter.
const LINE_MS: [f64; LINES] = [29.7, 34.3, 38.9, 43.1, 49.3, 55.7, 63.1, 71.9];
/// Input diffusers (Schroeder all-passes) per channel, their lengths in milliseconds and
/// their gain: they smear a transient into a dense burst before the network takes it.
const DIFFUSER_MS: [[f64; 2]; 2] = [[4.73, 3.61], [5.17, 3.37]];
const DIFFUSER_GAIN: f32 = 0.6;
/// Output below this level, with nothing sent, counts as silence (−120 dBFS).
const QUIET: f32 = 1e-6;

/// One Schroeder all-pass: a delay line with feed-forward and feedback of `g`.
#[derive(Clone, Debug)]
struct Diffuser {
    line: Vec<f32>,
    pos: usize,
}

impl Diffuser {
    fn new(len: usize) -> Self {
        Self {
            line: vec![0.0; len.max(1)],
            pos: 0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let delayed = self.line[self.pos];
        let v = x + DIFFUSER_GAIN * delayed;
        self.line[self.pos] = v;
        self.pos += 1;
        if self.pos == self.line.len() {
            self.pos = 0;
        }
        delayed - DIFFUSER_GAIN * v
    }
}

/// One delay line of the network with its decay gain and its damping (a one-pole low-pass
/// with unity gain at DC, so the set decay holds for low and middle frequencies and highs die
/// sooner, as in a room).
#[derive(Clone, Debug)]
struct Line {
    buf: Vec<f32>,
    pos: usize,
    decay: f32,
    input_gain: f32,
    damp: f32,
    damp_state: f32,
}

/// A stereo reverb: a feedback delay network of eight lines with a Hadamard mixing matrix,
/// two input diffusers per channel and a high-pass on what is sent, so the bass stays dry.
///
/// Everything is allocated in [`Reverb::new`]; [`Reverb::process`] allocates nothing. The
/// matrix is orthogonal and every line's gain is below one, so the tail can only decay. The
/// input is scaled so that a sustained signal sent at full level comes back at about its own
/// level, whatever the decay. When nothing is sent and the tail has fallen below −120 dBFS
/// for twice the longest line, the reverb sleeps (costs nothing) until something is sent.
#[derive(Clone, Debug)]
pub struct Reverb {
    lines: [Line; LINES],
    diffusers: [[Diffuser; 2]; 2],
    highpass: [Biquad; 2],
    quiet_for: usize,
    sleep_after: usize,
}

impl Reverb {
    /// A reverb whose tail falls by 60 dB in `decay_s` seconds (at low and middle
    /// frequencies), damped above `damping_hz`, with sends high-passed at `highpass_hz`.
    pub fn new(decay_s: f64, damping_hz: f64, highpass_hz: f64, sample_rate: f64) -> Self {
        let decay_s = decay_s.max(0.01);
        let damp = (-2.0 * PI * damping_hz.clamp(10.0, 0.49 * sample_rate) / sample_rate).exp();
        let lines = std::array::from_fn(|i| {
            let len = ((LINE_MS[i] / 1e3 * sample_rate).round() as usize).max(1);
            // 60 dB over `decay_s`: each pass through a line of `len` samples loses its share.
            let decay = 10f64.powf(-3.0 * len as f64 / (decay_s * sample_rate));
            Line {
                buf: vec![0.0; len],
                pos: 0,
                decay: decay as f32,
                input_gain: (1.0 - decay * decay).sqrt() as f32,
                damp: damp as f32,
                damp_state: 0.0,
            }
        });
        let diffusers = std::array::from_fn(|ch| {
            std::array::from_fn(|k| {
                Diffuser::new((DIFFUSER_MS[ch][k] / 1e3 * sample_rate).round() as usize)
            })
        });
        let hp = Biquad::new(Coefficients::highpass(
            highpass_hz,
            BUTTERWORTH_Q,
            sample_rate,
        ));
        let longest = (LINE_MS[LINES - 1] / 1e3 * sample_rate).ceil() as usize;
        Self {
            lines,
            diffusers,
            highpass: [hp; 2],
            quiet_for: usize::MAX / 2,
            sleep_after: 2 * longest,
        }
    }

    /// Whether the reverb is asleep: nothing sent and its tail below −120 dBFS.
    pub fn asleep(&self) -> bool {
        self.quiet_for >= self.sleep_after
    }

    /// Takes the summed sends `in_l`/`in_r` and adds the reverb's output to `out_l`/`out_r`.
    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32]) {
        let n = in_l.len().min(in_r.len()).min(out_l.len()).min(out_r.len());
        let silent_in = in_l[..n].iter().chain(&in_r[..n]).all(|&x| x == 0.0);
        if silent_in && self.asleep() {
            return;
        }
        let norm = 1.0 / (LINES as f32).sqrt();
        for i in 0..n {
            // Send: high-passed, then diffused.
            let mut x = [in_l[i], in_r[i]];
            for (ch, v) in x.iter_mut().enumerate() {
                let mut s = self.highpass[ch].tick(f64::from(*v)) as f32;
                for d in &mut self.diffusers[ch] {
                    s = d.tick(s);
                }
                *v = s;
            }
            // Read every line's end, damped.
            let mut y = [0.0f32; LINES];
            for (k, line) in self.lines.iter_mut().enumerate() {
                let out = line.buf[line.pos];
                line.damp_state = out + line.damp * (line.damp_state - out);
                y[k] = line.damp_state;
            }
            // Output: two orthogonal sign patterns over the lines, one per channel.
            let (mut l, mut r) = (0.0f32, 0.0f32);
            for (k, v) in y.iter().enumerate() {
                l += if k % 2 == 0 { *v } else { -*v };
                r += if k & 2 == 0 { *v } else { -*v };
            }
            let (l, r) = (l * norm, r * norm);
            out_l[i] += l;
            out_r[i] += r;
            // Mix (fast Walsh-Hadamard, orthonormal) and feed back with each line's decay.
            hadamard(&mut y);
            for (k, line) in self.lines.iter_mut().enumerate() {
                let input = x[k % 2] * line.input_gain;
                line.buf[line.pos] = y[k] * norm * line.decay + input;
                line.pos += 1;
                if line.pos == line.buf.len() {
                    line.pos = 0;
                }
            }
            let loud = l.abs().max(r.abs()) >= QUIET;
            if loud || in_l[i] != 0.0 || in_r[i] != 0.0 {
                self.quiet_for = 0;
            } else {
                self.quiet_for = self.quiet_for.saturating_add(1);
            }
        }
    }
}

/// In-place unnormalized Walsh-Hadamard transform of eight values.
#[inline]
fn hadamard(y: &mut [f32; LINES]) {
    let mut h = 1;
    while h < LINES {
        let mut i = 0;
        while i < LINES {
            for j in i..i + h {
                let (a, b) = (y[j], y[j + h]);
                y[j] = a + b;
                y[j + h] = a - b;
            }
            i += 2 * h;
        }
        h *= 2;
    }
}

/// Seed of the riser's noise: fixed, so every render of a timeline makes the same noise.
const RISER_SEED: u64 = 0x5DEE_CE66_D1CE_4E5B;

/// The riser: white noise through a band-pass whose centre the timeline moves (a DJ's "noise
/// sweep" that builds tension into a drop). The noise is a function of the output sample and
/// the channel only, so live and offline renders, and a render started anywhere, make the same
/// noise. The level is the noise's RMS after the band-pass, whatever the centre and Q.
#[derive(Clone, Debug)]
pub struct Riser {
    sample_rate: f64,
    q: f64,
    state: [[f64; 2]; 2],
}

impl Riser {
    /// A riser whose band-pass has quality `q` (higher is narrower, more whistling).
    pub fn new(q: f64, sample_rate: f64) -> Self {
        Self {
            sample_rate,
            q: q.clamp(0.1, 20.0),
            state: [[0.0; 2]; 2],
        }
    }

    /// Clears the filter.
    pub fn reset(&mut self) {
        self.state = [[0.0; 2]; 2];
    }

    /// Adds `n` samples of riser from output sample `t0` to `out_l`/`out_r`, at RMS `level`
    /// (linear) and band-pass centre `hz`, both per sample.
    pub fn process(
        &mut self,
        t0: u64,
        level: &[f32],
        hz: &[f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) {
        let k = 1.0 / self.q;
        for i in 0..out_l.len().min(out_r.len()).min(level.len()).min(hz.len()) {
            let fc = f64::from(hz[i]).clamp(10.0, 0.45 * self.sample_rate);
            // A unity-peak second-order band-pass passes π·fc/(2Q) Hz of white noise; uniform
            // noise in [−1, 1) has power 1/3 over sr/2 Hz.
            let passed = PI * fc / (3.0 * self.q * self.sample_rate);
            let scale = f64::from(level[i]) / passed.sqrt();
            let g = (PI * fc / self.sample_rate).tan();
            let a1 = 1.0 / (1.0 + g * (g + k));
            let a2 = g * a1;
            let a3 = g * a2;
            let t = t0 + i as u64;
            for (ch, out) in [&mut *out_l, &mut *out_r].into_iter().enumerate() {
                let v0 = noise(t, ch as u64) * scale;
                let [ic1, ic2] = &mut self.state[ch];
                let v3 = v0 - *ic2;
                let v1 = a1 * *ic1 + a2 * v3;
                let v2 = *ic2 + a2 * *ic1 + a3 * v3;
                *ic1 = 2.0 * v1 - *ic1;
                *ic2 = 2.0 * v2 - *ic2;
                out[i] += (k * v1) as f32;
            }
        }
    }
}

/// Uniform noise in [−1, 1) for output sample `t` and channel `ch` (SplitMix64 of both).
#[inline]
fn noise(t: u64, ch: u64) -> f64 {
    let mut z = RISER_SEED ^ t.wrapping_mul(2).wrapping_add(ch);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

#[cfg(test)]
mod tests;
