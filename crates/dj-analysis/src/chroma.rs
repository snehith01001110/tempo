//! Harmonic features: harmonic-percussive separation, tuning estimation and chroma.

use dj_core::config::KeyConfig;

use crate::signal::{Spectrogram, median};

/// Chroma and related per-frame features of a track.
pub(crate) struct Harmony {
    /// Frames per second.
    pub(crate) frame_rate: f64,
    /// Harmonic chroma per frame (C = index 0), magnitude-compressed, not normalized.
    pub(crate) chroma: Vec<[f32; 12]>,
    /// Chroma of the bass register (up to 250 Hz) per frame.
    pub(crate) bass_chroma: Vec<[f32; 12]>,
    /// Harmonic energy per frame (within the chroma band).
    pub(crate) harmonic_energy: Vec<f32>,
    /// Percussive energy per frame (within the chroma band).
    pub(crate) percussive_energy: Vec<f32>,
    /// Estimated tuning offset from A440, in cents.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) tuning_cents: f32,
}

const N_FFT: usize = 8192;
const HOP: usize = 2048;

impl Harmony {
    // Two-dimensional (frame, bin) indexing reads more clearly than zipped iterators here.
    #[allow(clippy::needless_range_loop)]
    pub(crate) fn new(signal: &[f32], sample_rate: u32, cfg: &KeyConfig) -> Self {
        let spec = Spectrogram {
            n_fft: N_FFT,
            sample_rate,
        };
        let lo_bin = spec.hz_bin(f64::from(cfg.chroma_min_hz)).max(1);
        let hi_bin = spec.hz_bin(f64::from(cfg.chroma_max_hz));
        let width = hi_bin + 1 - lo_bin;
        // Magnitudes of the chroma band only (HPSS is the expensive part), kept as they are
        // computed: the rest of each frame is never held (PF-02).
        let mut mag: Vec<Vec<f32>> =
            Vec::with_capacity(Spectrogram::frame_count(signal.len(), HOP));
        Spectrogram::walk(signal, sample_rate, N_FFT, HOP, |f| {
            mag.push(f[lo_bin..=hi_bin].to_vec());
        });
        let n_frames = mag.len();

        // Harmonic-percussive separation by median filtering (Fitzgerald 2010), soft masks,
        // one frame at a time: a frame's harmonic part is the median over time of each bin,
        // its percussive part the median over frequency.
        let half_t = (cfg.hpss_time_kernel_frames / 2) as usize;
        let half_f = (cfg.hpss_freq_kernel_bins / 2) as usize;
        let mut harmonic = vec![0.0f32; width];
        let mut percussive = vec![0.0f32; width];
        let mut column = Vec::with_capacity(2 * half_t + 1);
        let mut harmonic_energy = vec![0.0f32; n_frames];
        let mut percussive_energy = vec![0.0f32; n_frames];
        let mut h_mag = Vec::with_capacity(n_frames);
        for t in 0..n_frames {
            let t0 = t.saturating_sub(half_t);
            let t1 = (t + half_t).min(n_frames - 1);
            for b in 0..width {
                column.clear();
                column.extend((t0..=t1).map(|u| mag[u][b]));
                harmonic[b] = median(&column);
                let b0 = b.saturating_sub(half_f);
                let b1 = (b + half_f).min(width - 1);
                percussive[b] = median(&mag[t][b0..=b1]);
            }
            let mut row = vec![0.0f32; width];
            for b in 0..width {
                let (h, p) = (harmonic[b], percussive[b]);
                let (h2, p2) = (h * h, p * p);
                let mask = if h2 + p2 > 0.0 { h2 / (h2 + p2) } else { 0.0 };
                let m = mag[t][b];
                row[b] = m * mask;
                harmonic_energy[t] += (m * mask).powi(2);
                percussive_energy[t] += (m * (1.0 - mask)).powi(2);
            }
            h_mag.push(row);
        }
        drop(mag);

        let tuning_cents = if cfg.estimate_tuning {
            estimate_tuning(&h_mag, lo_bin, &spec)
        } else {
            0.0
        };

        // Map each bin to pitch classes with a triangular kernel one semitone wide.
        let bass_hi = spec.hz_bin(250.0);
        let mut chroma = vec![[0.0f32; 12]; n_frames];
        let mut bass_chroma = vec![[0.0f32; 12]; n_frames];
        let mapping: Vec<(usize, usize, f32, bool)> = (0..width)
            .filter_map(|b| {
                let bin = b + lo_bin;
                let hz = spec.bin_hz(bin);
                if hz <= 0.0 {
                    return None;
                }
                let midi = 69.0 + 12.0 * (hz / 440.0).log2() - f64::from(tuning_cents) / 100.0;
                let nearest = midi.round();
                let w = (1.0 - 2.0 * (midi - nearest).abs()).max(0.0) as f32;
                (w > 0.0).then(|| {
                    let pc = (nearest as i64).rem_euclid(12) as usize;
                    (b, pc, w, bin <= bass_hi)
                })
            })
            .collect();
        for t in 0..n_frames {
            for &(b, pc, w, is_bass) in &mapping {
                // Square-root compression keeps loud partials from dominating.
                let v = h_mag[t][b].sqrt() * w;
                chroma[t][pc] += v;
                if is_bass {
                    bass_chroma[t][pc] += v;
                }
            }
        }
        Self {
            frame_rate: f64::from(sample_rate) / HOP as f64,
            chroma,
            bass_chroma,
            harmonic_energy,
            percussive_energy,
            tuning_cents,
        }
    }

    /// Frame index nearest to `t` seconds.
    pub(crate) fn frame_at(&self, t: f64) -> usize {
        ((t * self.frame_rate).round().max(0.0) as usize).min(self.chroma.len().saturating_sub(1))
    }

    /// Sum of chroma over `[t0, t1)` seconds.
    pub(crate) fn chroma_between(&self, t0: f64, t1: f64, bass: bool) -> [f32; 12] {
        let src = if bass {
            &self.bass_chroma
        } else {
            &self.chroma
        };
        let (a, b) = (
            self.frame_at(t0),
            self.frame_at(t1).max(self.frame_at(t0) + 1),
        );
        let mut out = [0.0f32; 12];
        for frame in src.iter().take(b.min(src.len())).skip(a) {
            for (o, v) in out.iter_mut().zip(frame) {
                *o += v;
            }
        }
        out
    }
}

/// The loudness of the notes per beat is set by this quantile of the beats' loudest pitch
/// class: a beat as full as the track's fullest twentieth reads 255, a quieter one less, a
/// silent one 0 (scaling each beat to its own peak would make a kick's tone or noise look like
/// a chord).
const NOTES_FULL_QUANTILE: f64 = 0.95;

impl Harmony {
    /// Notes per beat (AN-05): for each beat from its time to the next (the last as long as the
    /// one before), the tuning-corrected chroma of the harmonic part (drums removed by the
    /// median-filter split), one byte per pitch class, scaled across the track
    /// ([`NOTES_FULL_QUANTILE`]).
    pub(crate) fn beat_notes(&self, beats: &[f64]) -> Vec<[u8; 12]> {
        let sums: Vec<[f32; 12]> = beats
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let end = beats
                    .get(i + 1)
                    .copied()
                    .unwrap_or_else(|| t + (t - beats[i.saturating_sub(1)]).max(0.1));
                let frames =
                    (self.frame_at(end).max(self.frame_at(t) + 1) - self.frame_at(t)) as f32;
                let c = self.chroma_between(t, end, false);
                c.map(|v| v / frames.max(1.0))
            })
            .collect();
        let mut peaks: Vec<f32> = sums
            .iter()
            .map(|c| c.iter().copied().fold(0.0f32, f32::max))
            .collect();
        peaks.sort_by(f32::total_cmp);
        let full = peaks
            .get(((peaks.len().saturating_sub(1)) as f64 * NOTES_FULL_QUANTILE).round() as usize)
            .copied()
            .unwrap_or(0.0);
        sums.iter()
            .map(|c| {
                let mut out = [0u8; 12];
                if full > 0.0 {
                    for (o, v) in out.iter_mut().zip(c) {
                        *o = (255.0 * v / full).round().clamp(0.0, 255.0) as u8;
                    }
                }
                out
            })
            .collect()
    }
}

/// Tuning offset in cents from the magnitude-weighted circular mean of spectral-peak deviations.
fn estimate_tuning(h_mag: &[Vec<f32>], lo_bin: usize, spec: &Spectrogram) -> f32 {
    let (mut sx, mut sy) = (0.0f64, 0.0f64);
    for frame in h_mag.iter().step_by(2) {
        for b in 1..frame.len().saturating_sub(1) {
            let (l, c, r) = (frame[b - 1], frame[b], frame[b + 1]);
            if c <= l || c <= r || c <= 0.0 {
                continue;
            }
            // Parabolic interpolation of the peak position.
            let denom = l - 2.0 * c + r;
            let delta = if denom.abs() > 1e-12 {
                0.5 * (l - r) / denom
            } else {
                0.0
            };
            let hz = spec.bin_hz(b + lo_bin) + f64::from(delta) * spec.bin_hz(1);
            if hz < 100.0 {
                continue;
            }
            let cents = 1200.0 * (hz / 440.0).log2();
            let dev = (cents / 100.0 - (cents / 100.0).round()) * std::f64::consts::TAU;
            let w = f64::from(c);
            sx += w * dev.cos();
            sy += w * dev.sin();
        }
    }
    if sx == 0.0 && sy == 0.0 {
        return 0.0;
    }
    (sy.atan2(sx) / std::f64::consts::TAU * 100.0) as f32
}

/// Cosine similarity of two chroma vectors (0 when either is silent).
pub(crate) fn cosine(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na <= 1e-9 || nb <= 1e-9 {
        0.0
    } else {
        dot / (na * nb)
    }
}
