//! Tempo evidence from the onset envelope.

use dj_core::config::TempoConfig;

use crate::onset::{ONSET_FPS, OnsetEnvelope};

/// Normalized autocorrelation of the onset strength for lags up to `max_lag` frames.
pub(crate) fn autocorrelation(strength: &[f32], max_lag: usize) -> Vec<f64> {
    let n = strength.len();
    let mean = strength.iter().map(|&x| f64::from(x)).sum::<f64>() / n.max(1) as f64;
    let x: Vec<f64> = strength.iter().map(|&v| f64::from(v) - mean).collect();
    let energy: f64 = x.iter().map(|v| v * v).sum::<f64>().max(1e-12);
    (0..=max_lag.min(n.saturating_sub(1)))
        .map(|lag| {
            let s: f64 = x[..n - lag].iter().zip(&x[lag..]).map(|(a, b)| a * b).sum();
            // Unbiased: compensate for the shrinking overlap.
            s / energy * n as f64 / (n - lag) as f64
        })
        .collect()
}

/// Log-normal tempo prior, 1 at the configured centre.
pub(crate) fn prior(bpm: f64, cfg: &TempoConfig) -> f64 {
    let octaves = (bpm / cfg.octave_prior_center_bpm).log2();
    (-0.5 * (octaves / cfg.octave_prior_width_octaves).powi(2)).exp()
}

/// Autocorrelation at the lag of `bpm`, interpolated.
pub(crate) fn acf_at(acf: &[f64], bpm: f64) -> f64 {
    let lag = 60.0 / bpm * ONSET_FPS;
    let i = lag.floor() as usize;
    if i + 1 >= acf.len() {
        return 0.0;
    }
    let frac = lag - i as f64;
    acf[i] * (1.0 - frac) + acf[i + 1] * frac
}

/// Tempo strength of `bpm`: autocorrelation at one to four periods (a tempo is only strong if
/// its multiples repeat too, which rejects dotted and syncopated periodicities), times the
/// prior.
pub(crate) fn strength(acf: &[f64], bpm: f64, cfg: &TempoConfig) -> f64 {
    let weights = [0.4, 0.3, 0.15, 0.15];
    let s: f64 = weights
        .iter()
        .enumerate()
        .map(|(m, w)| w * acf_at(acf, bpm / (m as f64 + 1.0)).max(0.0))
        .sum();
    s * prior(bpm, cfg)
}

/// The strongest tempo in the configured range, in BPM, refined to 0.01 BPM.
pub(crate) fn estimate(onset: &OnsetEnvelope, cfg: &TempoConfig) -> Option<f64> {
    let max_lag = (4.0 * 60.0 / cfg.min_bpm * ONSET_FPS).ceil() as usize + 2;
    let acf = autocorrelation(&onset.beat_strength, max_lag);
    let mut best: Option<(f64, f64)> = None;
    let mut bpm = cfg.min_bpm;
    while bpm <= cfg.max_bpm {
        let s = strength(&acf, bpm, cfg);
        if best.is_none_or(|(_, bs)| s > bs) {
            best = Some((bpm, s));
        }
        bpm += 0.25;
    }
    let (coarse, _) = best?;
    // Refine around the coarse peak.
    let mut fine = (coarse, strength(&acf, coarse, cfg));
    let mut b = coarse - 0.5;
    while b <= coarse + 0.5 {
        let s = strength(&acf, b, cfg);
        if s > fine.1 {
            fine = (b, s);
        }
        b += 0.01;
    }
    Some(fine.0)
}
