//! Onset features: a 100 fps spectral-flux envelope (tempo, beat tracking) and band-limited
//! high-resolution envelopes that locate where an attack *starts* (grid refinement).
//!
//! Attack invariance (ADR 0007): a soft kick reaches its peak many milliseconds after it starts,
//! a sharp kick almost at once. Placing beats on onset peaks or on the steepest rise would make
//! the grid depend on the drum sound. Instead each attack is located where its band envelope
//! first rises a few dB above the pre-onset floor.

use crate::signal::{Biquad, BiquadState, Spectrogram, mel_filterbank};

/// Frames per second of [`OnsetEnvelope`].
pub const ONSET_FPS: f64 = 100.0;

/// Spectral flux on a log-mel spectrogram at 100 frames per second.
pub struct OnsetEnvelope {
    /// Onset strength per frame, high-pass filtered and normalized to unit standard deviation.
    pub strength: Vec<f32>,
    /// Onset strength for beat tracking: broadband flux plus twice the low-band (kick) flux,
    /// each normalized. Kicks mark beats; broadband flux alone lets off-beat hats win.
    pub beat_strength: Vec<f32>,
    /// Log-mel band energies per frame (`bands[frame][band]`), for timbre features.
    pub mel: Vec<Vec<f32>>,
    /// Low-band (below 150 Hz) energy per frame, linear power.
    pub low_power: Vec<f32>,
    /// Full-band power per frame.
    pub power: Vec<f32>,
}

impl OnsetEnvelope {
    /// Number of mel bands.
    pub const BANDS: usize = 40;

    /// Computes the envelope of a mono signal.
    pub fn new(signal: &[f32], sample_rate: u32) -> Self {
        let hop = (f64::from(sample_rate) / ONSET_FPS).round() as usize;
        let filters = mel_filterbank(2048, sample_rate, Self::BANDS, 30.0, 11_000.0);
        let low_bin = (Spectrogram {
            n_fft: 2048,
            sample_rate,
        })
        .hz_bin(150.0);
        let n_frames = Spectrogram::frame_count(signal.len(), hop);
        let mut mel = Vec::with_capacity(n_frames);
        let mut low_power = Vec::with_capacity(n_frames);
        let mut power = Vec::with_capacity(n_frames);
        Spectrogram::walk(signal, sample_rate, 2048, hop, |frame| {
            let bands: Vec<f32> = filters
                .iter()
                .map(|taps| {
                    let e: f32 = taps
                        .iter()
                        .map(|&(bin, w)| frame[bin] * frame[bin] * w)
                        .sum();
                    (1.0 + 1_000.0 * e.sqrt()).ln()
                })
                .collect();
            mel.push(bands);
            low_power.push(frame[1..=low_bin].iter().map(|m| m * m).sum());
            power.push(frame.iter().map(|m| m * m).sum());
        });
        let flux_of = |bands: std::ops::Range<usize>| -> Vec<f32> {
            let mut flux = vec![0.0f32; mel.len()];
            for t in 1..mel.len() {
                flux[t] = mel[t][bands.clone()]
                    .iter()
                    .zip(&mel[t - 1][bands.clone()])
                    .map(|(a, b)| (a - b).max(0.0))
                    .sum();
            }
            flux
        };
        let strength = detrend_normalize(&flux_of(0..Self::BANDS));
        let low = detrend_normalize(&flux_of(0..LOW_BANDS));
        let beat_strength = strength
            .iter()
            .zip(&low)
            .map(|(b, l)| b + 2.0 * l)
            .collect::<Vec<f32>>();
        let beat_strength = detrend_normalize(&beat_strength);
        Self {
            strength,
            beat_strength,
            mel,
            low_power,
            power,
        }
    }

    /// Strength at time `t` seconds: the maximum within ±`radius_s`.
    pub fn peak_near(&self, t: f64, radius_s: f64) -> f32 {
        let c = (t * ONSET_FPS).round() as isize;
        let r = (radius_s * ONSET_FPS).round() as isize;
        let lo = (c - r).max(0) as usize;
        let hi = ((c + r).max(0) as usize).min(self.strength.len().saturating_sub(1));
        if lo > hi {
            return 0.0;
        }
        self.strength[lo..=hi].iter().copied().fold(0.0, f32::max)
    }
}

/// Mel bands below about 250 Hz (kick and bass).
const LOW_BANDS: usize = 4;

/// Removes slow trends (0.4 s moving average, clipped at zero) and normalizes to unit SD.
fn detrend_normalize(flux: &[f32]) -> Vec<f32> {
    let half = (0.2 * ONSET_FPS) as usize;
    let mut prefix = vec![0.0f64; flux.len() + 1];
    for (i, f) in flux.iter().enumerate() {
        prefix[i + 1] = prefix[i] + f64::from(*f);
    }
    let mut out: Vec<f32> = (0..flux.len())
        .map(|i| {
            let lo = i.saturating_sub(half);
            let hi = (i + half + 1).min(flux.len());
            let mean = (prefix[hi] - prefix[lo]) / (hi - lo) as f64;
            (f64::from(flux[i]) - mean).max(0.0) as f32
        })
        .collect();
    let n = out.len().max(1) as f64;
    let mean = out.iter().map(|&x| f64::from(x)).sum::<f64>() / n;
    let var = out
        .iter()
        .map(|&x| (f64::from(x) - mean).powi(2))
        .sum::<f64>()
        / n;
    let sd = var.sqrt().max(1e-9) as f32;
    for s in &mut out {
        *s /= sd;
    }
    out
}

/// An attack located near an expected beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attack {
    /// Where the attack starts, in seconds.
    pub start_s: f64,
    /// Rise above the pre-onset floor, in dB.
    pub jump_db: f32,
    /// Band index it was found in.
    pub band: usize,
    /// Peak level of the attack, in dB (band-relative scale).
    pub peak_db: f32,
}

/// Band-limited, high-resolution amplitude envelopes for attack location.
pub struct AttackEnvelopes {
    /// Envelope sample rate.
    pub rate: f64,
    /// Log-amplitude envelopes in dB, one per band.
    levels_db: Vec<Vec<f32>>,
    /// `LOOKAHEAD_S` in envelope samples: the running maximum of a band over the next `look`
    /// samples is computed where an attack is sought, not kept for the whole track (PF-02).
    look: usize,
    /// Level of each band's loudest events (99.5th percentile), in dB.
    reference_db: Vec<f32>,
    /// Processing latency of each band, measured on an ideal onset and subtracted.
    latency_s: Vec<f64>,
}

/// How far after a candidate start the attack's level is measured.
const LOOKAHEAD_S: f64 = 0.015;
/// Window after the jump point in which the attack's peak is sought.
const PEAK_WINDOW_S: f64 = 0.030;
/// Fractions of the peak excess whose crossings fit the attack's rise. Low fractions stay in
/// the initial part of the rise, where smooth attacks follow a power law.
const CROSSINGS: [f32; 3] = [0.1, 0.3, 0.6];
/// A rise smaller than this is not an attack.
const MIN_JUMP_DB: f32 = 3.0;
/// Jumps within this of the largest one count as equally large.
const JUMP_TOLERANCE_DB: f32 = 3.0;
/// Length of the pre-onset floor estimate.
const FLOOR_WINDOW_S: f64 = 0.010;

impl AttackEnvelopes {
    /// Band edges in Hz: kick attack (above sub-bass tails), mids, highs.
    pub const BANDS: [(f64, f64); 3] = [(80.0, 250.0), (250.0, 4_000.0), (4_000.0, 16_000.0)];

    /// Causal energy window per band, in seconds.
    pub const WINDOWS_S: [f64; 3] = [0.002, 0.001, 0.001];

    /// How far below a band's loudest events an attack may peak and still count fully, in dB.
    const LOUDNESS_RANGE_DB: f32 = 30.0;

    /// Computes the envelopes of a mono signal.
    ///
    /// Everything here is causal: band filters run forward only and energy is summed over a
    /// window that ends at the current sample, so no energy can appear before an onset.
    /// (Zero-phase filtering and the Hilbert transform smear onsets backwards in time.)
    pub fn new(signal: &[f32], sample_rate: u32) -> Self {
        Self::build(signal, sample_rate, &Self::BANDS, &Self::WINDOWS_S, true)
    }

    /// As [`AttackEnvelopes::new`] with explicit bands and windows (for experiments).
    #[doc(hidden)]
    pub fn with_bands(
        signal: &[f32],
        sample_rate: u32,
        bands: &[(f64, f64)],
        windows_s: &[f64],
    ) -> Self {
        Self::build(signal, sample_rate, bands, windows_s, true)
    }

    fn build(
        signal: &[f32],
        sample_rate: u32,
        bands: &[(f64, f64)],
        windows_s: &[f64],
        calibrate: bool,
    ) -> Self {
        let sr = f64::from(sample_rate);
        let factor = ((sr / 8_000.0).floor() as usize).max(1);
        let rate = sr / factor as f64;
        let mut levels_db: Vec<Vec<f32>> = Vec::with_capacity(bands.len());
        for (b, &(lo, hi)) in bands.iter().enumerate() {
            let hi = hi.min(0.45 * sr);
            let (hp, lp) = (Biquad::highpass(lo, sr), Biquad::lowpass(hi, sr));
            let (mut hp_state, mut lp_state) = (BiquadState::default(), BiquadState::default());
            let w = ((windows_s[b] * sr).round() as usize).max(1);
            // Causal mean energy over the last `w` samples, sampled every `factor` samples,
            // from running sums of energy: `prefix[i]` is the energy of samples `0..i`. Only the
            // last `w + 1` sums are kept (in a ring), never the band or all its sums.
            let mut prefix = vec![0.0f64; w + 1];
            let mut env: Vec<f32> = Vec::with_capacity(signal.len().div_ceil(factor));
            let mut sum = 0.0f64;
            for (i, &x) in signal.iter().enumerate() {
                let s = lp_state.next(&lp, hp_state.next(&hp, x));
                sum += f64::from(s * s);
                let hi = i + 1;
                prefix[hi % (w + 1)] = sum;
                if i % factor == 0 {
                    let lo = hi.saturating_sub(w);
                    env.push(((sum - prefix[lo % (w + 1)]) / w as f64).sqrt() as f32);
                }
            }
            let peak = crate::signal::percentile(&env, 99.5).max(1e-9);
            let floor = peak * 1e-4;
            for e in &mut env {
                *e = 20.0 * (*e + floor).log10();
            }
            levels_db.push(env);
        }
        let look = (LOOKAHEAD_S * rate).round() as usize;
        let reference_db = levels_db
            .iter()
            .map(|l| crate::signal::percentile(l, 99.5))
            .collect();
        let mut envelopes = Self {
            rate,
            levels_db,
            look,
            reference_db,
            latency_s: vec![0.0; bands.len()],
        };
        if calibrate {
            envelopes.latency_s = (0..bands.len())
                .map(|b| band_latency(sample_rate, bands, windows_s, b))
                .collect();
        }
        envelopes
    }

    /// Level of `band` (dB) at envelope index `i`, for diagnostics.
    #[doc(hidden)]
    pub fn level_at(&self, band: usize, i: usize) -> f32 {
        self.levels_db[band][i]
    }

    /// Finds the most salient attack within ±`window_s` of `t`.
    ///
    /// Each band's candidate is scored by its jump, discounted when it peaks far below that
    /// band's loudest events (a tiny event over a near-silent floor is not a beat). The kick band
    /// wins whenever it is at least half as salient as the best band, so kicks define the beat.
    pub fn attack_near(&self, t: f64, window_s: f64) -> Option<Attack> {
        let mut scored: Vec<(f32, Attack)> = (0..self.levels_db.len())
            .filter_map(|band| {
                let a = self.attack_in_band(band, t, window_s)?;
                let deficit = (self.reference_db[band] - a.peak_db).max(0.0);
                let loudness = (1.0 - deficit / Self::LOUDNESS_RANGE_DB).clamp(0.0, 1.0);
                Some((a.jump_db * loudness, a))
            })
            .collect();
        let best = scored.iter().map(|(s, _)| *s).fold(0.0f32, f32::max);
        if best <= 0.0 {
            return None;
        }
        if let Some(kick) = scored.iter().find(|(s, a)| a.band == 0 && *s >= 0.5 * best) {
            return Some(kick.1);
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.first().map(|(score, a)| Attack {
            jump_db: *score,
            ..*a
        })
    }

    /// Finds the attack within ±`window_s` of `t` in one band.
    pub fn attack_in_band(&self, band: usize, t: f64, window_s: f64) -> Option<Attack> {
        let level = &self.levels_db[band];
        let n = level.len();
        let lo = ((t - window_s) * self.rate).floor().max(0.0) as usize;
        let hi = (((t + window_s) * self.rate).ceil() as usize).min(n.saturating_sub(1));
        if lo >= hi {
            return None;
        }
        // The running maximum over the next `look` samples, for `lo..=hi`: the same values as
        // over the whole band, since each window ends where the band's would.
        let ahead_from_lo = forward_max(&level[lo..(hi + self.look + 1).min(n)], self.look);
        let ahead = |i: usize| ahead_from_lo[i - lo];
        // The jump: the largest rise from a point to the maximum shortly after it. Its argmax
        // sits on the pre-onset floor just before the rise.
        let jump = (lo..=hi)
            .map(|i| ahead(i) - level[i])
            .fold(f32::MIN, f32::max);
        if jump <= MIN_JUMP_DB {
            return None;
        }
        // Dips in a fluctuating floor also see the attack within the look-ahead; the latest
        // near-maximal jump is the point just before the real rise.
        let j_idx = (lo..=hi)
            .rev()
            .find(|&i| ahead(i) - level[i] >= jump - JUMP_TOLERANCE_DB)
            .unwrap_or(lo);
        // Floor: the upper part (90th percentile) of the level before the jump point, so floor
        // fluctuations do not count as the start of the attack.
        let fw = (FLOOR_WINDOW_S * self.rate).round() as usize;
        let f_lo = j_idx.saturating_sub(fw);
        let floor = crate::signal::percentile(&level[f_lo..=j_idx], 90.0);
        // Start: fit excess(t) = A * ((t - t0) / T)^n to three crossings of the rise (fractions
        // `CROSSINGS` of the peak excess over the floor) and extrapolate to t0. A step gives t0 at
        // the onset; a smooth attack is traced back to where it begins, whatever its length.
        let floor_amp = 10f32.powf(floor / 20.0);
        let excess = |i: usize| -> f32 {
            let a = 10f32.powf(level[i] / 20.0);
            (a * a - floor_amp * floor_amp).max(0.0).sqrt()
        };
        let peak_end = (j_idx + (PEAK_WINDOW_S * self.rate).round() as usize).min(n - 1);
        let peak = (j_idx..=peak_end).map(excess).fold(0.0f32, f32::max);
        if peak <= 0.0 {
            return None;
        }
        let crossing = |fraction: f32| -> Option<f64> {
            let target = fraction * peak;
            let mut prev = excess(j_idx);
            for i in j_idx + 1..=peak_end {
                let cur = excess(i);
                if cur >= target {
                    let frac = if cur > prev {
                        f64::from((target - prev) / (cur - prev))
                    } else {
                        0.0
                    };
                    return Some((i - 1) as f64 + frac.clamp(0.0, 1.0));
                }
                prev = cur;
            }
            None
        };
        let [p1, p2, p3] = CROSSINGS;
        let (Some(t1), Some(t2), Some(t3)) = (crossing(p1), crossing(p2), crossing(p3)) else {
            return None;
        };
        // The fit may not reach back into the pre-onset floor (noise can push it there).
        let earliest = j_idx as f64 - 0.001 * self.rate;
        let start = power_law_origin(CROSSINGS.map(f64::from), [t1, t2, t3]).clamp(earliest, t1);
        Some(Attack {
            start_s: start / self.rate - self.latency_s[band],
            jump_db: ahead(j_idx) - floor,
            band,
            peak_db: ahead(j_idx),
        })
    }
}

/// Latency of one band's processing: where an ideal instantaneous onset (a burst at the band's
/// centre frequency starting at full amplitude) is located, minus where it really starts.
fn band_latency(sample_rate: u32, bands: &[(f64, f64)], windows_s: &[f64], band: usize) -> f64 {
    let sr = f64::from(sample_rate);
    let (lo, hi) = bands[band];
    let hz = (lo * hi.min(0.45 * sr)).sqrt();
    let onset_s = 0.25;
    let n = (0.5 * sr) as usize;
    let start = (onset_s * sr) as usize;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            if i < start {
                0.0
            } else {
                let t = (i - start) as f64 / sr;
                (std::f64::consts::TAU * hz * t).sin() as f32 * 0.5
            }
        })
        .collect();
    let env = AttackEnvelopes::build(
        &x,
        sample_rate,
        &bands[band..=band],
        &windows_s[band..=band],
        false,
    );
    env.attack_in_band(0, onset_s, 0.02)
        .map_or(0.0, |a| a.start_s - onset_s)
}

/// Origin `t0` of a power-law rise `x(t) = ((t - t0) / T)^n` through three crossings `times[i]`
/// of the fractions `p[i]` of its peak. The exponent is solved by bisection in `[0.5, 4]`.
fn power_law_origin(p: [f64; 3], times: [f64; 3]) -> f64 {
    let [t1, t2, t3] = times;
    let (d12, d23) = (t2 - t1, t3 - t2);
    if d12 <= 1e-9 || d23 <= 1e-9 {
        return t1;
    }
    let observed = d23 / d12;
    // ratio(n) = (p3^(1/n) - p2^(1/n)) / (p2^(1/n) - p1^(1/n)), decreasing in n.
    let ratio = |n: f64| {
        let r = |x: f64| x.powf(1.0 / n);
        (r(p[2]) - r(p[1])) / (r(p[1]) - r(p[0]))
    };
    let (mut lo, mut hi) = (0.5f64, 4.0f64);
    let n = if observed >= ratio(lo) {
        lo
    } else if observed <= ratio(hi) {
        hi
    } else {
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            if ratio(mid) > observed {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    };
    let r1 = p[0].powf(1.0 / n);
    let r2 = p[1].powf(1.0 / n);
    t1 - d12 * r1 / (r2 - r1)
}

/// `out[i] = max(x[i..=i+w])` via a monotonic deque.
fn forward_max(x: &[f32], w: usize) -> Vec<f32> {
    let n = x.len();
    let mut out = vec![f32::MIN; n];
    let mut deque: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    // Walk backwards so the window [i, i+w] is "behind" us.
    for i in (0..n).rev() {
        while deque.back().is_some_and(|&j| x[j] <= x[i]) {
            deque.pop_back();
        }
        deque.push_back(i);
        while deque.front().is_some_and(|&j| j > i + w) {
            deque.pop_front();
        }
        if let Some(&j) = deque.front() {
            out[i] = x[j];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_law_origin_recovers_t0() {
        for n in [0.7f64, 1.0, 2.0, 3.0] {
            let (t0, t) = (5.0f64, 12.0f64);
            let p = [0.1, 0.3, 0.6];
            let times = p.map(|f: f64| t0 + t * f.powf(1.0 / n));
            assert!((power_law_origin(p, times) - t0).abs() < 1e-6, "n={n}");
        }
    }

    #[test]
    fn forward_max_matches_brute_force() {
        let x: Vec<f32> = (0..200).map(|i| ((i * 37) % 23) as f32).collect();
        let fm = forward_max(&x, 5);
        for i in 0..x.len() {
            let want = x[i..(i + 6).min(x.len())]
                .iter()
                .copied()
                .fold(f32::MIN, f32::max);
            assert_eq!(fm[i], want, "{i}");
        }
    }
}
