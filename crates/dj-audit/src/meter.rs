//! Streaming meters: rendered audio in, curves out.
//!
//! Every curve has one value per [`STEP_S`] of output time, so curves from different renders
//! of the same set line up by index once their start times are aligned.

use serde::{Deserialize, Serialize};

/// Resolution of the loudness and bass curves, in seconds.
pub const STEP_S: f64 = 0.1;
/// Energy window of the onset envelope, in onset steps (10 ms: longer than a bassline's ripple,
/// shorter than the gap between drum hits). The envelope peaks once a hit has filled the
/// window, `ONSET_WINDOW_STEPS - 1` steps after it starts.
pub const ONSET_WINDOW_STEPS: usize = 10;

/// Resolution of the onset envelope, in seconds (1 ms: beat offsets are judged in ms).
pub const ONSET_STEP_S: f64 = 0.001;
/// Floor of every level curve: silence reads as this, never as minus infinity.
pub const FLOOR_DB: f32 = -70.0;
/// Upper edge of the bass band, in Hz.
pub const BASS_HZ: f64 = 150.0;

/// What a render sounded like, step by step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Curves {
    /// Output time of the first value, in seconds.
    pub start_s: f64,
    /// EBU R128 momentary loudness (400 ms window), LUFS, every [`STEP_S`].
    pub momentary: Vec<f32>,
    /// EBU R128 short-term loudness (3 s window), LUFS, every [`STEP_S`].
    pub short_term: Vec<f32>,
    /// Level of the band below [`BASS_HZ`], dB RMS over each step.
    pub bass: Vec<f32>,
    /// Onset strength every [`ONSET_STEP_S`] (rectified rise of log energy); empty unless asked
    /// for. Not serialized: it is large and only used while measuring.
    #[serde(skip)]
    pub onset: Vec<f32>,
}

impl Curves {
    /// Index of the value at output time `t` (clamped to the curve).
    pub fn index(&self, t: f64) -> usize {
        let i = ((t - self.start_s) / STEP_S).round();
        if i <= 0.0 || self.momentary.is_empty() {
            0
        } else {
            (i as usize).min(self.momentary.len() - 1)
        }
    }

    /// Output time of value `i`.
    pub fn time(&self, i: usize) -> f64 {
        self.start_s + i as f64 * STEP_S
    }

    /// Index range covering output times `from..=to`, within the curve.
    pub fn range(&self, from: f64, to: f64) -> std::ops::Range<usize> {
        if self.momentary.is_empty() || to < self.start_s {
            return 0..0;
        }
        let a = self.index(from.max(self.start_s));
        let b = self.index(to) + 1;
        a..b.max(a)
    }
}

/// A second-order section (RBJ low-pass).
#[derive(Clone, Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn lowpass(hz: f64, q: f64, sr: f64) -> Self {
        let w = 2.0 * std::f64::consts::PI * hz / sr;
        let alpha = w.sin() / (2.0 * q);
        let c = w.cos();
        let a0 = 1.0 + alpha;
        Self {
            b: [(1.0 - c) / 2.0 / a0, (1.0 - c) / a0, (1.0 - c) / 2.0 / a0],
            a: [-2.0 * c / a0, (1.0 - alpha) / a0],
            z: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

fn db(power: f64) -> f32 {
    if power <= 1e-12 {
        FLOOR_DB
    } else {
        ((10.0 * power.log10()) as f32).max(FLOOR_DB)
    }
}

fn lufs(v: Result<f64, ebur128::Error>) -> f32 {
    match v {
        Ok(x) if x.is_finite() => (x as f32).max(FLOOR_DB),
        _ => FLOOR_DB,
    }
}

/// Measures a stereo stream as it is rendered.
pub struct Meter {
    ebu: ebur128::EbuR128,
    step: usize,
    filled: usize,
    bass: [Biquad; 2],
    bass_acc: f64,
    onset_hop: usize,
    onset_acc: f64,
    onset_n: usize,
    /// Energy of the last `2 × ONSET_WINDOW_STEPS` onset steps, oldest first.
    onset_ring: std::collections::VecDeque<f64>,
    with_onsets: bool,
    curves: Curves,
}

impl Meter {
    /// A meter for audio at `sample_rate_hz` whose first frame is output time `start_s`.
    /// `with_onsets` also records the onset envelope (for beat alignment).
    ///
    /// # Errors
    ///
    /// When the loudness meter cannot be created for this rate.
    pub fn new(sample_rate_hz: u32, start_s: f64, with_onsets: bool) -> Result<Self, String> {
        let sr = f64::from(sample_rate_hz);
        let ebu = ebur128::EbuR128::new(2, sample_rate_hz, ebur128::Mode::S)
            .map_err(|e| format!("loudness meter: {e:?}"))?;
        // Fourth-order Butterworth: two sections.
        let bass = [
            Biquad::lowpass(BASS_HZ, 0.541_196, sr),
            Biquad::lowpass(BASS_HZ, 1.306_563, sr),
        ];
        Ok(Self {
            ebu,
            step: (STEP_S * sr).round() as usize,
            filled: 0,
            bass,
            bass_acc: 0.0,
            onset_hop: (ONSET_STEP_S * sr).round().max(1.0) as usize,
            onset_acc: 0.0,
            onset_n: 0,
            onset_ring: std::collections::VecDeque::with_capacity(2 * ONSET_WINDOW_STEPS),
            with_onsets,
            curves: Curves {
                start_s,
                ..Curves::default()
            },
        })
    }

    /// Adds frames.
    pub fn push(&mut self, left: &[f32], right: &[f32]) {
        let n = left.len().min(right.len());
        let mut at = 0;
        while at < n {
            let take = (self.step - self.filled).min(n - at);
            let (l, r) = (&left[at..at + take], &right[at..at + take]);
            let _ = self.ebu.add_frames_planar_f32(&[l, r]);
            for i in 0..take {
                let mono = (f64::from(l[i]) + f64::from(r[i])) * 0.5;
                let first = self.bass[0].run(mono);
                let low = self.bass[1].run(first);
                self.bass_acc += low * low;
                if self.with_onsets {
                    self.onset_acc += mono * mono;
                    self.onset_n += 1;
                    if self.onset_n == self.onset_hop {
                        // Rise of the energy over the last window against the window before:
                        // a window spans several cycles of a bassline, so its ripple does not
                        // read as attacks; a drum hit does.
                        if self.onset_ring.len() == 2 * ONSET_WINDOW_STEPS {
                            self.onset_ring.pop_front();
                        }
                        self.onset_ring
                            .push_back(self.onset_acc / self.onset_n as f64);
                        let rise = if self.onset_ring.len() == 2 * ONSET_WINDOW_STEPS {
                            let (old, new) = self.onset_ring.iter().enumerate().fold(
                                (0.0, 0.0),
                                |(o, n), (i, e)| {
                                    if i < ONSET_WINDOW_STEPS {
                                        (o + e, n)
                                    } else {
                                        (o, n + e)
                                    }
                                },
                            );
                            ((new + 1e-10).log10() - (old + 1e-10).log10()).max(0.0)
                        } else {
                            0.0
                        };
                        self.curves.onset.push(rise as f32);
                        self.onset_acc = 0.0;
                        self.onset_n = 0;
                    }
                }
            }
            self.filled += take;
            at += take;
            if self.filled == self.step {
                self.curves
                    .momentary
                    .push(lufs(self.ebu.loudness_momentary()));
                self.curves
                    .short_term
                    .push(lufs(self.ebu.loudness_shortterm()));
                self.curves.bass.push(db(self.bass_acc / self.step as f64));
                self.bass_acc = 0.0;
                self.filled = 0;
            }
        }
    }

    /// The curves measured so far.
    pub fn finish(self) -> Curves {
        self.curves
    }
}

/// Power mean of levels in dB (the level of the combined energy), or the floor when empty.
pub fn power_mean(levels: &[f32]) -> f32 {
    if levels.is_empty() {
        return FLOOR_DB;
    }
    let p: f64 = levels
        .iter()
        .map(|v| 10f64.powf(f64::from(*v) / 10.0))
        .sum::<f64>()
        / levels.len() as f64;
    db(p)
}

/// Integrated loudness (ITU-R BS.1770-4) from a momentary curve: its values are the 400 ms
/// gating blocks, one every [`STEP_S`] (75 % overlap), gated at −70 LUFS and then 10 LU under
/// the mean of what passed. The floor when nothing passes.
pub fn integrated(momentary: &[f32]) -> f32 {
    let loud: Vec<f32> = momentary
        .iter()
        .copied()
        .filter(|x| *x > FLOOR_DB)
        .collect();
    if loud.is_empty() {
        return FLOOR_DB;
    }
    let gate = power_mean(&loud) - 10.0;
    let kept: Vec<f32> = loud.into_iter().filter(|x| *x > gate).collect();
    power_mean(&kept)
}

/// The `q`-quantile (0..=1) of `values`, ignoring the floor (silence), or the floor.
pub fn quantile(values: &[f32], q: f64) -> f32 {
    let mut v: Vec<f32> = values
        .iter()
        .copied()
        .filter(|x| *x > FLOOR_DB + 0.5)
        .collect();
    if v.is_empty() {
        return FLOOR_DB;
    }
    v.sort_by(f32::total_cmp);
    let i = ((v.len() - 1) as f64 * q.clamp(0.0, 1.0)).round() as usize;
    v[i]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn tone(hz: f64, amp: f32, seconds: f64, sr: u32) -> Vec<f32> {
        (0..(seconds * f64::from(sr)) as usize)
            .map(|i| {
                amp * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(sr)).sin() as f32
            })
            .collect()
    }

    #[test]
    fn a_tone_12_db_quieter_reads_12_db_quieter() {
        let sr = 48_000;
        let mut m = Meter::new(sr, 10.0, false).unwrap();
        let loud = tone(1000.0, 0.5, 5.0, sr);
        let quiet = tone(1000.0, 0.5 * 10f32.powf(-12.0 / 20.0), 5.0, sr);
        m.push(&loud, &loud);
        m.push(&quiet, &quiet);
        let c = m.finish();
        assert_eq!(c.momentary.len(), 100);
        assert!((c.start_s - 10.0).abs() < 1e-9);
        let a = c.momentary[40];
        let b = c.momentary[90];
        assert!(((a - b) - 12.0).abs() < 0.2, "{a} {b}");
    }

    #[test]
    fn the_bass_band_sees_low_tones_only() {
        let sr = 48_000;
        let mut m = Meter::new(sr, 0.0, false).unwrap();
        let low = tone(60.0, 0.5, 2.0, sr);
        let high = tone(2000.0, 0.5, 2.0, sr);
        m.push(&low, &low);
        m.push(&high, &high);
        let c = m.finish();
        assert!(c.bass[10] > -10.0, "{}", c.bass[10]);
        assert!(c.bass[30] < -50.0, "{}", c.bass[30]);
    }

    #[test]
    fn onsets_mark_clicks_to_the_millisecond() {
        let sr = 48_000;
        let mut m = Meter::new(sr, 0.0, true).unwrap();
        let mut x = vec![0.0f32; sr as usize];
        for k in 0..4 {
            let at = (0.2 + 0.25 * f64::from(k)) * f64::from(sr);
            for i in 0..200 {
                x[at as usize + i] = 0.8 * (1.0 - i as f32 / 200.0);
            }
        }
        m.push(&x, &x);
        let c = m.finish();
        let peaks: Vec<usize> = (1..c.onset.len() - 1)
            .filter(|&i| {
                c.onset[i] > 1.0 && c.onset[i] >= c.onset[i - 1] && c.onset[i] > c.onset[i + 1]
            })
            .collect();
        // The envelope peaks once the window has filled with the click: a fixed delay.
        let delay = ONSET_WINDOW_STEPS - 1;
        assert_eq!(
            peaks,
            vec![200 + delay, 450 + delay, 700 + delay, 950 + delay],
            "{peaks:?}"
        );
    }

    #[test]
    fn quantiles_and_power_means() {
        assert_eq!(quantile(&[-10.0, -20.0, -30.0, FLOOR_DB], 1.0), -10.0);
        assert_eq!(quantile(&[-10.0, -20.0, -30.0], 0.0), -30.0);
        assert!((power_mean(&[-10.0, -10.0]) + 10.0).abs() < 1e-4);
        // Integrated loudness: silence out, then blocks 10 LU under the mean out.
        assert!((integrated(&[-10.0, -10.0, -40.0, FLOOR_DB]) + 10.0).abs() < 1e-4);
        assert_eq!(integrated(&[FLOOR_DB]), FLOOR_DB);
        // Equal energy at -10 and silence: 3 dB lower.
        assert!((power_mean(&[-10.0, -100.0]) + 13.01).abs() < 0.05);
    }
}
