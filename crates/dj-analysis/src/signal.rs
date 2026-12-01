//! Offline signal-processing helpers for analysis (not real-time code).

use std::f64::consts::PI;
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};
use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Resampler};

use crate::traits::AnalysisError;

/// Resamples mono audio. Returns a copy when the rates match. Output is time-aligned with the
/// input (the resampler's delay is removed).
pub(crate) fn resample(
    samples: &[f32],
    from_hz: u32,
    to_hz: u32,
) -> Result<Vec<f32>, AnalysisError> {
    if from_hz == to_hz || samples.is_empty() {
        return Ok(samples.to_vec());
    }
    let mut resampler = Fft::<f32>::new(from_hz as usize, to_hz as usize, 1024, 1, FixedSync::Both)
        .map_err(|e| AnalysisError::Failed(format!("resampler: {e}")))?;
    let input = vec![samples.to_vec()];
    let adapter = SequentialSliceOfVecs::new(&input, 1, samples.len())
        .map_err(|e| AnalysisError::Failed(format!("resampler input: {e}")))?;
    let out = resampler
        .process_all(&adapter, samples.len(), None)
        .map_err(|e| AnalysisError::Failed(format!("resampling: {e}")))?;
    let expected = (samples.len() as f64 * f64::from(to_hz) / f64::from(from_hz)).round() as usize;
    let mut data = out.take_data();
    data.truncate(expected);
    Ok(data)
}

/// Periodic Hann window.
pub(crate) fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()) as f32)
        .collect()
}

/// Magnitude spectrogram with centred frames: frame `i` is centred on sample `i * hop`.
pub(crate) struct Spectrogram {
    /// FFT size.
    pub(crate) n_fft: usize,
    /// Sample rate of the analysed signal.
    pub(crate) sample_rate: u32,
    /// `frames[i][bin]`, bins `0..=n_fft/2`.
    pub(crate) frames: Vec<Vec<f32>>,
}

impl Spectrogram {
    /// Computes the spectrogram of `signal`.
    pub(crate) fn new(signal: &[f32], sample_rate: u32, n_fft: usize, hop: usize) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fft: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(n_fft);
        let window = hann(n_fft);
        let n_frames = signal.len() / hop + 1;
        let half = n_fft / 2;
        let mut input = fft.make_input_vec();
        let mut output: Vec<Complex32> = fft.make_output_vec();
        let mut frames = Vec::with_capacity(n_frames);
        for f in 0..n_frames {
            let centre = f * hop;
            for (i, slot) in input.iter_mut().enumerate() {
                let idx = centre as isize + i as isize - half as isize;
                let s = if idx >= 0 && (idx as usize) < signal.len() {
                    signal[idx as usize]
                } else {
                    0.0
                };
                *slot = s * window[i];
            }
            // The FFT only fails on mismatched buffer lengths, which cannot happen here.
            let _ = fft.process(&mut input, &mut output);
            frames.push(output.iter().map(|c| c.norm()).collect());
        }
        Self {
            n_fft,
            sample_rate,
            frames,
        }
    }

    /// Frequency of `bin` in Hz.
    pub(crate) fn bin_hz(&self, bin: usize) -> f64 {
        bin as f64 * f64::from(self.sample_rate) / self.n_fft as f64
    }

    /// Bin index nearest `hz`.
    pub(crate) fn hz_bin(&self, hz: f64) -> usize {
        ((hz * self.n_fft as f64 / f64::from(self.sample_rate)).round() as usize)
            .min(self.n_fft / 2)
    }
}

/// Triangular mel filterbank: `filters[band]` = list of `(bin, weight)`.
pub(crate) fn mel_filterbank(
    n_fft: usize,
    sample_rate: u32,
    bands: usize,
    fmin: f64,
    fmax: f64,
) -> Vec<Vec<(usize, f32)>> {
    let mel = |hz: f64| 2595.0 * (1.0 + hz / 700.0).log10();
    let inv = |m: f64| 700.0 * (10f64.powf(m / 2595.0) - 1.0);
    let (m0, m1) = (mel(fmin), mel(fmax));
    let edges: Vec<f64> = (0..bands + 2)
        .map(|i| inv(m0 + (m1 - m0) * i as f64 / (bands + 1) as f64))
        .collect();
    let bin_hz = f64::from(sample_rate) / n_fft as f64;
    (0..bands)
        .map(|b| {
            let (lo, mid, hi) = (edges[b], edges[b + 1], edges[b + 2]);
            let mut taps = Vec::new();
            let first = (lo / bin_hz).floor() as usize;
            let last = ((hi / bin_hz).ceil() as usize).min(n_fft / 2);
            for bin in first..=last {
                let f = bin as f64 * bin_hz;
                let w = if f <= lo || f >= hi {
                    0.0
                } else if f <= mid {
                    (f - lo) / (mid - lo)
                } else {
                    (hi - f) / (hi - mid)
                };
                if w > 0.0 {
                    taps.push((bin, w as f32));
                }
            }
            // Very narrow low bands can miss every bin centre; give them their nearest bin.
            if taps.is_empty() {
                taps.push((((mid / bin_hz).round() as usize).min(n_fft / 2), 1.0));
            }
            taps
        })
        .collect()
}

/// A second-order section (RBJ cookbook), applied forward and backward for zero phase.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
}

impl Biquad {
    /// Butterworth-Q low-pass at `hz`.
    pub(crate) fn lowpass(hz: f64, sample_rate: f64) -> Self {
        Self::rbj(hz, sample_rate, false)
    }

    /// Butterworth-Q high-pass at `hz`.
    pub(crate) fn highpass(hz: f64, sample_rate: f64) -> Self {
        Self::rbj(hz, sample_rate, true)
    }

    fn rbj(hz: f64, sample_rate: f64, high: bool) -> Self {
        let w0 = 2.0 * PI * hz / sample_rate;
        let alpha = w0.sin() / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let cos = w0.cos();
        let a0 = 1.0 + alpha;
        let (b0, b1, b2) = if high {
            ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0)
        } else {
            ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0)
        };
        Self {
            b: [b0 / a0, b1 / a0, b2 / a0],
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
        }
    }

    /// Filters forward only (causal: no output before the input that causes it).
    pub(crate) fn filter(&self, x: &mut [f32]) {
        self.run(x);
    }

    fn run(&self, x: &mut [f32]) {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0, 0.0, 0.0);
        for s in x.iter_mut() {
            let x0 = f64::from(*s);
            let y0 =
                self.b[0] * x0 + self.b[1] * x1 + self.b[2] * x2 - self.a[0] * y1 - self.a[1] * y2;
            x2 = x1;
            x1 = x0;
            y2 = y1;
            y1 = y0;
            *s = y0 as f32;
        }
    }
}

/// Median of a small slice (copies).
pub(crate) fn median(values: &[f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    let mid = v.len() / 2;
    v.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    v[mid]
}

/// Percentile (0..=100) of a slice, by sorting a copy.
pub(crate) fn percentile(values: &[f32], p: f64) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let idx = ((p / 100.0) * (v.len() - 1) as f64).round() as usize;
    v[idx.min(v.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_preserves_timing() {
        // An impulse at 1.0 s stays at 1.0 s after 48k -> 44.1k.
        let mut x = vec![0.0f32; 96_000];
        x[48_000] = 1.0;
        let y = resample(&x, 48_000, 44_100).unwrap();
        assert_eq!(y.len(), 88_200);
        let peak = y
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        assert!((peak as i64 - 44_100).abs() <= 1, "{peak}");
    }

    #[test]
    fn spectrogram_finds_a_sine() {
        let sr = 44_100;
        let x: Vec<f32> = (0..sr)
            .map(|i| (2.0 * PI * 1000.0 * f64::from(i) / f64::from(sr)).sin() as f32)
            .collect();
        let s = Spectrogram::new(&x, sr, 4096, 1024);
        let frame = &s.frames[20];
        let peak = frame
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert!((s.bin_hz(peak) - 1000.0).abs() < 11.0);
    }

    #[test]
    fn causal_filter_has_no_output_before_input() {
        let sr = 44_100.0;
        let mut x = vec![0.0f32; 4_410];
        x[2_000] = 1.0;
        Biquad::lowpass(500.0, sr).filter(&mut x);
        assert!(x[..2_000].iter().all(|&s| s == 0.0));
        assert!(x[2_000..2_100].iter().any(|&s| s != 0.0));
    }
}
