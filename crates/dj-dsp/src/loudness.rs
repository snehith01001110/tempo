//! Momentary loudness of the output (HU-07): K-weighted mean square over 400 ms, every
//! 100 ms, as ITU-R BS.1770 and EBU R128 define it (the same definition as the analysis and
//! the audit), and the sample peak of each 100 ms block. Real-time safe: fixed state, no
//! allocation.

use crate::filters::{Biquad, Coefficients};

/// Blocks per momentary window (4 × 100 ms).
const BLOCKS: usize = 4;

/// The two K-weighting stages at `sample_rate` (BS.1770 pre-filter and RLB high-pass), in the
/// order they are applied. The analysis weights its per-band beat levels with the same stages.
pub fn k_weighting(sample_rate: f64) -> (Coefficients, Coefficients) {
    use std::f64::consts::PI;
    // Stage 1: high shelf.
    let (f0, g, q) = (
        1_681.974_450_955_533,
        3.999_843_853_973_347,
        0.707_175_236_955_419_6,
    );
    let k = (PI * f0 / sample_rate).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Coefficients::raw(
        (vh + vb * k / q + k * k) / a0,
        2.0 * (k * k - vh) / a0,
        (vh - vb * k / q + k * k) / a0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    );
    // Stage 2: high-pass.
    let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
    let k = (PI * f0 / sample_rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Coefficients::raw(
        1.0,
        -2.0,
        1.0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    );
    (shelf, hp)
}

/// A reading: momentary loudness over the last 400 ms and the peak of the last 100 ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// Momentary loudness, LUFS (−70 or below is silence).
    pub lufs: f32,
    /// Sample peak of the last block, dBFS.
    pub peak_db: f32,
}

/// Stereo momentary loudness meter.
#[derive(Clone, Debug)]
pub struct MomentaryMeter {
    stages: [[Biquad; 2]; 2],
    block_len: usize,
    acc: f64,
    n: usize,
    peak: f32,
    blocks: [f64; BLOCKS],
    next: usize,
    filled: usize,
}

impl MomentaryMeter {
    /// A meter at `sample_rate`.
    pub fn new(sample_rate: u32) -> Self {
        let (shelf, hp) = k_weighting(f64::from(sample_rate));
        let ch = [Biquad::new(shelf), Biquad::new(hp)];
        Self {
            stages: [ch, ch],
            block_len: (sample_rate / 10).max(1) as usize,
            acc: 0.0,
            n: 0,
            peak: 0.0,
            blocks: [0.0; BLOCKS],
            next: 0,
            filled: 0,
        }
    }

    /// Feeds a stereo block; returns the reading of the last 100 ms block it completed, if
    /// any.
    pub fn push(&mut self, left: &[f32], right: &[f32]) -> Option<Reading> {
        let mut out = None;
        for (l, r) in left.iter().zip(right) {
            let mut e = 0.0;
            for (ch, x) in self.stages.iter_mut().zip([*l, *r]) {
                let s1 = ch[0].tick(f64::from(x));
                let y = ch[1].tick(s1);
                e += y * y;
            }
            self.acc += e;
            self.peak = self.peak.max(l.abs()).max(r.abs());
            self.n += 1;
            if self.n == self.block_len {
                self.blocks[self.next] = self.acc / self.n as f64;
                self.next = (self.next + 1) % BLOCKS;
                self.filled = (self.filled + 1).min(BLOCKS);
                let mean = self.blocks[..self.filled].iter().sum::<f64>() / self.filled as f64;
                out = Some(Reading {
                    lufs: (-0.691 + 10.0 * mean.max(1e-12).log10()) as f32,
                    peak_db: 20.0 * self.peak.max(1e-9).log10(),
                });
                self.acc = 0.0;
                self.n = 0;
                self.peak = 0.0;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_scale_stereo_997_hz_sine_reads_about_0_lufs() {
        // BS.1770: a 0 dBFS 997 Hz sine reads −3.01 LKFS in one channel; in both, 0.
        let sr = 48_000;
        let x: Vec<f32> = (0..sr)
            .map(|i| (std::f64::consts::TAU * 997.0 * i as f64 / f64::from(sr)).sin() as f32)
            .collect();
        let mut m = MomentaryMeter::new(sr);
        let r = m.push(&x, &x).unwrap_or(Reading {
            lufs: f32::NAN,
            peak_db: f32::NAN,
        });
        assert!((r.lufs - 0.0).abs() < 0.1, "{}", r.lufs);
        assert!(r.peak_db.abs() < 0.01);
    }

    #[test]
    fn it_reads_what_ebur128_reads() {
        let sr = 48_000u32;
        let amp = 10f32.powf(-20.0 / 20.0);
        let x: Vec<f32> = (0..2 * sr)
            .map(|i| {
                amp * (std::f64::consts::TAU * 440.0 * f64::from(i) / f64::from(sr)).sin() as f32
                    + 0.3
                        * amp
                        * (std::f64::consts::TAU * 3000.0 * f64::from(i) / f64::from(sr)).sin()
                            as f32
            })
            .collect();
        let mut m = MomentaryMeter::new(sr);
        let mut last = None;
        for (l, r) in x.chunks(128).zip(x.chunks(128)) {
            if let Some(reading) = m.push(l, r) {
                last = Some(reading.lufs);
            }
        }
        let mut e =
            ebur128::EbuR128::new(2, sr, ebur128::Mode::M).unwrap_or_else(|e| panic!("{e:?}"));
        e.add_frames_planar_f32(&[&x, &x])
            .unwrap_or_else(|e| panic!("{e:?}"));
        let reference = e.loudness_momentary().unwrap_or_else(|e| panic!("{e:?}"));
        let ours = f64::from(last.unwrap_or(f32::NAN));
        assert!(
            (ours - reference).abs() < 0.2,
            "ours {ours:.2}, ebur128 {reference:.2}"
        );
    }
}
