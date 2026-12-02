//! Biquads, the three-band isolator and the state-variable filter.

use std::f64::consts::PI;

/// Normalized biquad coefficients (`a0 = 1`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefficients {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

/// Butterworth Q.
pub const BUTTERWORTH_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

impl Coefficients {
    fn rbj(kind: Kind, hz: f64, q: f64, sample_rate: f64) -> Self {
        let w0 = 2.0 * PI * (hz / sample_rate).clamp(1e-6, 0.499);
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        let (b0, b1, b2) = match kind {
            Kind::Lowpass => ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0),
            Kind::Highpass => ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0),
            Kind::Allpass => (1.0 - alpha, -2.0 * cos, 1.0 + alpha),
        };
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// Low-pass.
    pub fn lowpass(hz: f64, q: f64, sample_rate: f64) -> Self {
        Self::rbj(Kind::Lowpass, hz, q, sample_rate)
    }

    /// High-pass.
    pub fn highpass(hz: f64, q: f64, sample_rate: f64) -> Self {
        Self::rbj(Kind::Highpass, hz, q, sample_rate)
    }

    /// All-pass.
    pub fn allpass(hz: f64, q: f64, sample_rate: f64) -> Self {
        Self::rbj(Kind::Allpass, hz, q, sample_rate)
    }

    /// Coefficients given directly (`b0 b1 b2` over `1 a1 a2`).
    pub fn raw(b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> Self {
        Self { b0, b1, b2, a1, a2 }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Lowpass,
    Highpass,
    Allpass,
}

/// One biquad section (transposed direct form II) for one channel.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    c: Coefficients,
    s1: f64,
    s2: f64,
}

impl Biquad {
    /// A section with the given coefficients and silent state.
    pub fn new(c: Coefficients) -> Self {
        Self {
            c,
            s1: 0.0,
            s2: 0.0,
        }
    }

    /// Processes one sample.
    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let y = self.c.b0 * x + self.s1;
        self.s1 = self.c.b1 * x - self.c.a1 * y + self.s2;
        self.s2 = self.c.b2 * x - self.c.a2 * y;
        y
    }

    /// Clears the state.
    pub fn reset(&mut self) {
        self.s1 = 0.0;
        self.s2 = 0.0;
    }
}

/// Fourth-order Linkwitz-Riley section (two Butterworth biquads).
#[derive(Clone, Copy, Debug)]
struct Lr4 {
    a: Biquad,
    b: Biquad,
}

impl Lr4 {
    fn new(c: Coefficients) -> Self {
        Self {
            a: Biquad::new(c),
            b: Biquad::new(c),
        }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        self.b.tick(self.a.tick(x))
    }
}

/// One channel of the three-band isolator.
#[derive(Clone, Copy, Debug)]
struct IsolatorChannel {
    low_lp: Lr4,
    rest_hp: Lr4,
    low_ap: Biquad,
    mid_lp: Lr4,
    high_hp: Lr4,
}

/// Three-band isolator EQ from Linkwitz-Riley crossovers.
///
/// low = AP_hi(LP_lo(x)), mid = LP_hi(HP_lo(x)), high = HP_hi(HP_lo(x)). The all-pass on the
/// low band matches the phase of the upper crossover, so at unity gains the bands sum to an
/// all-pass: a flat magnitude response. A band gain of zero kills that band completely.
#[derive(Clone, Debug)]
pub struct Isolator {
    channels: [IsolatorChannel; 2],
}

impl Isolator {
    /// An isolator with crossovers at `low_mid_hz` and `mid_high_hz`.
    pub fn new(low_mid_hz: f64, mid_high_hz: f64, sample_rate: f64) -> Self {
        let ch = IsolatorChannel {
            low_lp: Lr4::new(Coefficients::lowpass(
                low_mid_hz,
                BUTTERWORTH_Q,
                sample_rate,
            )),
            rest_hp: Lr4::new(Coefficients::highpass(
                low_mid_hz,
                BUTTERWORTH_Q,
                sample_rate,
            )),
            low_ap: Biquad::new(Coefficients::allpass(
                mid_high_hz,
                BUTTERWORTH_Q,
                sample_rate,
            )),
            mid_lp: Lr4::new(Coefficients::lowpass(
                mid_high_hz,
                BUTTERWORTH_Q,
                sample_rate,
            )),
            high_hp: Lr4::new(Coefficients::highpass(
                mid_high_hz,
                BUTTERWORTH_Q,
                sample_rate,
            )),
        };
        Self { channels: [ch; 2] }
    }

    /// Splits one channel into its three bands, exactly as [`Isolator::process`] weighs them
    /// (the left channel's filters; for offline use, such as waveforms).
    pub fn split(&mut self, x: f32) -> (f32, f32, f32) {
        let ch = &mut self.channels[0];
        let x = f64::from(x);
        let lo = ch.low_ap.tick(ch.low_lp.tick(x));
        let rest = ch.rest_hp.tick(x);
        (
            lo as f32,
            ch.mid_lp.tick(rest) as f32,
            ch.high_hp.tick(rest) as f32,
        )
    }

    /// Filters `left` and `right` in place with per-sample band gains.
    pub fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        low: &[f32],
        mid: &[f32],
        high: &[f32],
    ) {
        for (ch, buf) in self.channels.iter_mut().zip([left, right]) {
            for (i, s) in buf.iter_mut().enumerate() {
                let x = f64::from(*s);
                let lo = ch.low_ap.tick(ch.low_lp.tick(x));
                let rest = ch.rest_hp.tick(x);
                let m = ch.mid_lp.tick(rest);
                let h = ch.high_hp.tick(rest);
                *s = (lo * f64::from(low[i]) + m * f64::from(mid[i]) + h * f64::from(high[i]))
                    as f32;
            }
        }
    }
}

/// Zero-delay-feedback state-variable filter (Simper / Cytomic), one channel.
#[derive(Clone, Copy, Debug, Default)]
struct SvfState {
    ic1: f64,
    ic2: f64,
}

/// State-variable high-pass or low-pass with per-sample cutoff and Q (stereo).
#[derive(Clone, Debug)]
pub struct Svf {
    highpass: bool,
    sample_rate: f64,
    state: [SvfState; 2],
    last_cutoff: f64,
    last_q: f64,
    g: f64,
    k: f64,
}

impl Svf {
    /// A high-pass (`highpass = true`) or low-pass filter.
    pub fn new(highpass: bool, sample_rate: f64) -> Self {
        Self {
            highpass,
            sample_rate,
            state: [SvfState::default(); 2],
            last_cutoff: f64::NAN,
            last_q: f64::NAN,
            g: 0.0,
            k: 0.0,
        }
    }

    /// Clears the state.
    pub fn reset(&mut self) {
        self.state = [SvfState::default(); 2];
    }

    /// Filters in place with per-sample cutoff (Hz) and Q.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], cutoff: &[f32], q: &[f32]) {
        for i in 0..left.len() {
            let fc = f64::from(cutoff[i]).clamp(1.0, 0.49 * self.sample_rate);
            let qq = f64::from(q[i]).clamp(0.1, 20.0);
            if fc != self.last_cutoff || qq != self.last_q {
                self.g = (PI * fc / self.sample_rate).tan();
                self.k = 1.0 / qq;
                self.last_cutoff = fc;
                self.last_q = qq;
            }
            let (g, k) = (self.g, self.k);
            let a1 = 1.0 / (1.0 + g * (g + k));
            let a2 = g * a1;
            let a3 = g * a2;
            for (st, buf) in self.state.iter_mut().zip([&mut *left, &mut *right]) {
                let v0 = f64::from(buf[i]);
                let v3 = v0 - st.ic2;
                let v1 = a1 * st.ic1 + a2 * v3;
                let v2 = st.ic2 + a2 * st.ic1 + a3 * v3;
                st.ic1 = 2.0 * v1 - st.ic1;
                st.ic2 = 2.0 * v2 - st.ic2;
                let out = if self.highpass { v0 - k * v1 - v2 } else { v2 };
                buf[i] = out as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, sr: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * PI * hz * i as f64 / sr).sin() as f32)
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn isolator_is_flat_at_unity() {
        let sr = 48_000.0;
        let n = 48_000;
        let ones = vec![1.0f32; n];
        let mut worst = 0.0f64;
        for hz in [
            30.0, 100.0, 200.0, 250.0, 300.0, 1_000.0, 3_000.0, 4_000.0, 5_000.0, 12_000.0,
            18_000.0,
        ] {
            let mut iso = Isolator::new(250.0, 4_000.0, sr);
            let x = sine(hz, sr, n);
            let (mut l, mut r) = (x.clone(), x.clone());
            iso.process(&mut l, &mut r, &ones, &ones, &ones);
            // Skip the start-up transient.
            let db = 20.0 * (rms(&l[n / 2..]) / rms(&x[n / 2..])).log10();
            assert!(db.abs() < 0.1, "{hz} Hz: {db:.3} dB");
            worst = worst.max(db.abs());
        }
        println!("isolator at unity: worst deviation {worst:.4} dB");
    }

    #[test]
    fn isolator_kills_bands() {
        let sr = 48_000.0;
        let n = 48_000;
        let (ones, zeros) = (vec![1.0f32; n], vec![0.0f32; n]);
        let mut iso = Isolator::new(250.0, 4_000.0, sr);
        let x = sine(60.0, sr, n);
        let (mut l, mut r) = (x.clone(), x.clone());
        iso.process(&mut l, &mut r, &zeros, &ones, &ones);
        let db = 20.0 * (rms(&l[n / 2..]) / rms(&x[n / 2..])).log10();
        assert!(db < -40.0, "60 Hz with the low band killed: {db:.1} dB");
    }

    #[test]
    fn svf_lowpass_and_highpass_attenuate_out_of_band() {
        let sr = 48_000.0;
        let n = 48_000;
        let x = sine(8_000.0, sr, n);
        let cutoff = vec![500.0f32; n];
        let q = vec![std::f32::consts::FRAC_1_SQRT_2; n];
        let mut lp = Svf::new(false, sr);
        let (mut l, mut r) = (x.clone(), x.clone());
        lp.process(&mut l, &mut r, &cutoff, &q);
        assert!(20.0 * (rms(&l[n / 2..]) / rms(&x[n / 2..])).log10() < -40.0);
        let x = sine(50.0, sr, n);
        let cutoff = vec![2_000.0f32; n];
        let mut hp = Svf::new(true, sr);
        let (mut l, mut r) = (x.clone(), x.clone());
        hp.process(&mut l, &mut r, &cutoff, &q);
        assert!(20.0 * (rms(&l[n / 2..]) / rms(&x[n / 2..])).log10() < -40.0);
    }
}
