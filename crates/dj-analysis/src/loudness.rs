//! EBU R128 loudness and silent head/tail detection.

use dj_core::analysis::{AudioBounds, Loudness};
use dj_core::config::SilenceConfig;
use ebur128::{EbuR128, Mode};

use crate::traits::AnalysisError;

/// Below this a signal has ended (above 16-bit dither, below anything played), in dBFS.
pub(crate) const SIGNAL_FLOOR_DBFS: f32 = -90.0;

/// Hop of the short-term loudness series, in seconds.
pub(crate) const SHORT_TERM_HOP_S: f64 = 0.5;
/// Hop of the momentary loudness series, in seconds (five per short-term hop).
pub(crate) const MOMENTARY_HOP_S: f64 = 0.1;

/// Measures integrated loudness, true peak, short-term loudness every 0.5 s and momentary
/// loudness every 0.1 s, fed in pieces as a file decodes, so the file is never held whole
/// (PF-02). The meter sees the same 0.1 s blocks whatever the pieces are, so the result does
/// not depend on them.
pub(crate) struct Meter {
    meter: EbuR128,
    channels: usize,
    hop: usize,
    per_short: usize,
    block_ms: u32,
    /// Interleaved frames not yet given to the meter.
    pending: Vec<f32>,
    k: usize,
    short_term: Vec<f32>,
    momentary: Vec<f32>,
    blocks: Vec<f32>,
}

fn meter_err(e: ebur128::Error) -> AnalysisError {
    AnalysisError::Failed(format!("loudness: {e}"))
}

fn lufs(v: f64) -> f32 {
    if v.is_finite() { v as f32 } else { -70.0 }
}

impl Meter {
    /// A meter for audio with `channels` channels at `rate`.
    pub(crate) fn new(channels: usize, rate: u32) -> Result<Self, AnalysisError> {
        let channels = channels.max(1);
        let mut meter = EbuR128::new(channels as u32, rate, Mode::I | Mode::S | Mode::TRUE_PEAK)
            .map_err(meter_err)?;
        let block_ms = (MOMENTARY_HOP_S * 1e3).round() as u32;
        meter.set_max_window(block_ms.max(400)).map_err(meter_err)?;
        let hop = ((MOMENTARY_HOP_S * f64::from(rate)) as usize).max(1);
        Ok(Self {
            meter,
            channels,
            hop,
            per_short: (SHORT_TERM_HOP_S / MOMENTARY_HOP_S).round() as usize,
            block_ms,
            pending: Vec::with_capacity(2 * hop * channels),
            k: 0,
            short_term: Vec::new(),
            momentary: Vec::new(),
            blocks: Vec::new(),
        })
    }

    /// Adds the next piece (planar, one slice per channel).
    pub(crate) fn push(&mut self, piece: &[&[f32]]) -> Result<(), AnalysisError> {
        let frames = piece.first().map_or(0, |c| c.len());
        for i in 0..frames {
            for ch in piece {
                self.pending.push(ch[i]);
            }
            // A full block is measured once another frame follows it: the last block of the
            // file (full or not) is measured by `finish`, which also reads the short-term value.
            if self.pending.len() > self.hop * self.channels {
                self.block(self.hop * self.channels, false)?;
            }
        }
        Ok(())
    }

    fn block(&mut self, samples: usize, last: bool) -> Result<(), AnalysisError> {
        self.meter
            .add_frames_f32(&self.pending[..samples])
            .map_err(meter_err)?;
        self.pending.drain(..samples);
        self.momentary
            .push(lufs(self.meter.loudness_momentary().map_err(meter_err)?));
        self.blocks.push(lufs(
            self.meter
                .loudness_window(self.block_ms)
                .map_err(meter_err)?,
        ));
        self.k += 1;
        if self.k.is_multiple_of(self.per_short) || last {
            self.short_term
                .push(lufs(self.meter.loudness_shortterm().map_err(meter_err)?));
        }
        Ok(())
    }

    /// The measurement.
    pub(crate) fn finish(mut self) -> Result<Loudness, AnalysisError> {
        if !self.pending.is_empty() {
            self.block(self.pending.len(), true)?;
        }
        let integrated = self.meter.loudness_global().map_err(meter_err)?;
        let mut peak = 0.0f64;
        for ch in 0..self.channels {
            peak = peak.max(self.meter.true_peak(ch as u32).map_err(meter_err)?);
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
            short_term_lufs: self.short_term,
            short_term_hop_s: SHORT_TERM_HOP_S,
            momentary_lufs: self.momentary,
            momentary_hop_s: MOMENTARY_HOP_S,
            block_lufs: self.blocks,
        })
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use dj_core::decode::DecodedAudio;

    /// The measurement as it was made on the whole decoded file before PF-02, kept as the
    /// reference the pieces must match.
    fn measure_whole(audio: &DecodedAudio) -> Loudness {
        let channels = audio.channels.len().max(1);
        let rate = audio.sample_rate_hz;
        let mut meter =
            EbuR128::new(channels as u32, rate, Mode::I | Mode::S | Mode::TRUE_PEAK).unwrap();
        let block_ms = (MOMENTARY_HOP_S * 1e3).round() as u32;
        meter.set_max_window(block_ms.max(400)).unwrap();
        let hop = ((MOMENTARY_HOP_S * f64::from(rate)) as usize).max(1);
        let per_short = (SHORT_TERM_HOP_S / MOMENTARY_HOP_S).round() as usize;
        let frames = audio.frames();
        let (mut short_term, mut momentary, mut blocks) = (Vec::new(), Vec::new(), Vec::new());
        let mut interleaved = Vec::new();
        let (mut start, mut k) = (0, 0usize);
        while start < frames {
            let end = (start + hop).min(frames);
            interleaved.clear();
            for i in start..end {
                for ch in &audio.channels {
                    interleaved.push(ch[i]);
                }
            }
            meter.add_frames_f32(&interleaved).unwrap();
            momentary.push(lufs(meter.loudness_momentary().unwrap()));
            blocks.push(lufs(meter.loudness_window(block_ms).unwrap()));
            k += 1;
            if k.is_multiple_of(per_short) || end == frames {
                short_term.push(lufs(meter.loudness_shortterm().unwrap()));
            }
            start = end;
        }
        let integrated = meter.loudness_global().unwrap();
        let mut peak = 0.0f64;
        for ch in 0..channels {
            peak = peak.max(meter.true_peak(ch as u32).unwrap());
        }
        Loudness {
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
        }
    }

    #[test]
    fn pieces_of_any_size_measure_as_the_whole_file() {
        let rate = 44_100;
        // Exactly 70 blocks, and one frame more: the last block full, and a block of one.
        for frames in [70 * 4_410, 70 * 4_410 + 1] {
            let wave = |phase: f64| -> Vec<f32> {
                (0..frames)
                    .map(|i| {
                        let t = i as f64 / f64::from(rate);
                        (0.3 * (t * 0.7).sin()
                            * (2.0 * std::f64::consts::PI * 220.0 * t + phase).sin())
                            as f32
                    })
                    .collect()
            };
            let audio = DecodedAudio {
                sample_rate_hz: rate,
                channels: vec![wave(0.0), wave(1.0)],
                gapless_trimmed: true,
                codec: "pcm".to_owned(),
            };
            let whole = measure_whole(&audio);
            for size in [1, 1_000, 4_410, 4_411, frames] {
                let mut meter = Meter::new(2, rate).unwrap();
                let mut start = 0;
                while start < frames {
                    let end = (start + size).min(frames);
                    meter
                        .push(&[
                            &audio.channels[0][start..end],
                            &audio.channels[1][start..end],
                        ])
                        .unwrap();
                    start = end;
                }
                assert_eq!(
                    meter.finish().unwrap(),
                    whole,
                    "{frames} frames in pieces of {size}"
                );
            }
        }
    }
}
