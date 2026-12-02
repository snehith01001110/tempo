//! EBU R128 loudness and silent head/tail detection.

use dj_core::analysis::{AudioBounds, Loudness};
use dj_core::config::SilenceConfig;
use dj_core::decode::DecodedAudio;
use ebur128::{EbuR128, Mode};

use crate::traits::AnalysisError;

/// Below this a signal has ended (above 16-bit dither, below anything played), in dBFS.
pub(crate) const SIGNAL_FLOOR_DBFS: f32 = -90.0;

/// Hop of the short-term loudness series, in seconds.
pub(crate) const SHORT_TERM_HOP_S: f64 = 0.5;
/// Hop of the momentary loudness series, in seconds (five per short-term hop).
pub(crate) const MOMENTARY_HOP_S: f64 = 0.1;

/// Measures integrated loudness, true peak, short-term loudness every 0.5 s and momentary
/// loudness every 0.1 s.
pub(crate) fn measure(audio: &DecodedAudio) -> Result<Loudness, AnalysisError> {
    let channels = audio.channels.len().max(1);
    let rate = audio.sample_rate_hz;
    let err = |e: ebur128::Error| AnalysisError::Failed(format!("loudness: {e}"));
    let mut meter =
        EbuR128::new(channels as u32, rate, Mode::I | Mode::S | Mode::TRUE_PEAK).map_err(err)?;
    let block_ms = (MOMENTARY_HOP_S * 1e3).round() as u32;
    meter.set_max_window(block_ms.max(400)).map_err(err)?;
    let hop = ((MOMENTARY_HOP_S * f64::from(rate)) as usize).max(1);
    let per_short = (SHORT_TERM_HOP_S / MOMENTARY_HOP_S).round() as usize;
    let frames = audio.frames();
    let mut interleaved = Vec::with_capacity(hop * channels);
    let mut short_term = Vec::with_capacity(frames / (hop * per_short) + 1);
    let mut momentary = Vec::with_capacity(frames / hop + 1);
    let mut blocks = Vec::with_capacity(frames / hop + 1);
    let lufs = |v: f64| if v.is_finite() { v as f32 } else { -70.0 };
    let mut start = 0;
    let mut k = 0usize;
    while start < frames {
        let end = (start + hop).min(frames);
        interleaved.clear();
        for i in start..end {
            for ch in &audio.channels {
                interleaved.push(ch[i]);
            }
        }
        meter.add_frames_f32(&interleaved).map_err(err)?;
        momentary.push(lufs(meter.loudness_momentary().map_err(err)?));
        blocks.push(lufs(meter.loudness_window(block_ms).map_err(err)?));
        k += 1;
        if k.is_multiple_of(per_short) || end == frames {
            short_term.push(lufs(meter.loudness_shortterm().map_err(err)?));
        }
        start = end;
    }
    let integrated = meter.loudness_global().map_err(err)?;
    let mut peak = 0.0f64;
    for ch in 0..channels {
        peak = peak.max(meter.true_peak(ch as u32).map_err(err)?);
    }
    Ok(Loudness {
        integrated_lufs: if integrated.is_finite() {
            integrated
        } else {
            -70.0
        },
        true_peak_dbtp: if peak > 0.0 {
            20.0 * peak.log10()
        } else {
            -120.0
        },
        short_term_lufs: short_term,
        short_term_hop_s: SHORT_TERM_HOP_S,
        momentary_lufs: momentary,
        momentary_hop_s: MOMENTARY_HOP_S,
        block_lufs: blocks,
    })
}

/// Start of the first and end of the last window whose RMS exceeds the silence threshold.
pub(crate) fn audible_bounds(mono: &[f32], sample_rate: u32, cfg: &SilenceConfig) -> AudioBounds {
    let w = ((f64::from(cfg.window_ms) * 1e-3 * f64::from(sample_rate)) as usize).max(1);
    let threshold = 10f64.powf(f64::from(cfg.threshold_dbfs) / 20.0);
    let loud = |chunk: &[f32]| {
        let e: f64 = chunk.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        (e / chunk.len().max(1) as f64).sqrt() >= threshold
    };
    let n_windows = mono.len().div_ceil(w);
    let first = (0..n_windows).find(|&i| loud(&mono[i * w..((i + 1) * w).min(mono.len())]));
    let last = (0..n_windows)
        .rev()
        .find(|&i| loud(&mono[i * w..((i + 1) * w).min(mono.len())]));
    let sr = f64::from(sample_rate);
    match (first, last) {
        (Some(a), Some(b)) => {
            // Refine the start to the first sample above the threshold inside the window.
            let lo = a * w;
            let start = mono[lo..((a + 1) * w).min(mono.len())]
                .iter()
                .position(|&s| f64::from(s.abs()) >= threshold)
                .map_or(lo, |p| lo + p);
            AudioBounds {
                start_s: start as f64 / sr,
                end_s: (((b + 1) * w).min(mono.len())) as f64 / sr,
            }
        }
        _ => AudioBounds {
            start_s: 0.0,
            end_s: mono.len() as f64 / sr,
        },
    }
}
