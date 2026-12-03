//! The stems layer (ST-04): each stem's loudness per beat, measured from the stems as they are
//! stored, keyed by the separator apart from the beat analysis (ADR 0024).
//!
//! Each channel goes through the BS.1770 K-weighting stages, as the mix map's band levels do
//! (AN-01), and the meter keeps only each stem's power per 1 ms block, so it can be fed the
//! stems piece by piece while a separator makes them, holding nothing that grows with the
//! track but 4 bytes per stem per millisecond.

use dj_core::stems::{STEM_LAYER_VERSION, Stem, StemAudio, StemLayer, beats_digest};
use dj_dsp::{Biquad, k_weighting};

use crate::bands::ATTACK_LEAD_S;
use crate::traits::AnalysisError;

/// Levels below this read as silence, LUFS.
const FLOOR_LUFS: f32 = -70.0;
/// Resolution of the stored powers, seconds.
const BLOCK_S: f64 = 0.001;
/// The body level is this percentile of a stem's beat levels.
const BODY_PERCENTILE: f64 = 0.9;
/// A window sounds when it is no more than this under its stem's body level, dB.
const SOUNDS_BELOW_BODY_DB: f32 = 20.0;
/// The window the sounding share is judged on, seconds (a few periods of a low voice).
const SHARE_WINDOW_S: f64 = 0.01;
/// How far either side the mix's level is judged for its fall, seconds (about a bar).
const FALL_REACH_S: f64 = 2.0;
/// The most the mix's fall lowers the sounding threshold, dB.
const FALL_MAX_DB: f32 = 30.0;

/// One stem's weighting and block powers.
struct Meter {
    channels: Vec<(Biquad, Biquad)>,
    filled: usize,
    acc: f64,
    blocks: Vec<f32>,
}

/// Streams a track's four stems into per-block powers, then per-beat loudness.
pub struct StemMeter {
    rate: u32,
    block_len: usize,
    stems: Vec<(Stem, Meter)>,
}

impl StemMeter {
    /// A meter for stems of `channels` channels at `rate`.
    pub fn new(channels: usize, rate: u32) -> Self {
        let sr = f64::from(rate.max(1));
        let (shelf, high_pass) = k_weighting(sr);
        Self {
            rate,
            block_len: ((BLOCK_S * sr).round() as usize).max(1),
            stems: Stem::ALL
                .iter()
                .map(|&s| {
                    (
                        s,
                        Meter {
                            channels: (0..channels)
                                .map(|_| (Biquad::new(shelf), Biquad::new(high_pass)))
                                .collect(),
                            filled: 0,
                            acc: 0.0,
                            blocks: Vec::new(),
                        },
                    )
                })
                .collect(),
        }
    }

    /// Takes the next piece of `stem` (planar, one slice per channel, all the same length).
    pub fn push(&mut self, stem: Stem, piece: &[&[f32]]) -> Result<(), AnalysisError> {
        let block_len = self.block_len;
        let Some((_, m)) = self.stems.iter_mut().find(|(s, _)| *s == stem) else {
            return Ok(());
        };
        if piece.len() != m.channels.len() {
            return Err(AnalysisError::Failed(format!(
                "stem meter: {} channels, expected {}",
                piece.len(),
                m.channels.len()
            )));
        }
        let frames = piece.first().map_or(0, |c| c.len());
        for i in 0..frames {
            for ((shelf, hp), samples) in m.channels.iter_mut().zip(piece) {
                let x = f64::from(samples.get(i).copied().unwrap_or(0.0));
                let y = hp.tick(shelf.tick(x));
                m.acc += y * y;
            }
            m.filled += 1;
            if m.filled == block_len {
                m.blocks.push((m.acc / block_len as f64) as f32);
                m.acc = 0.0;
                m.filled = 0;
            }
        }
        Ok(())
    }

    /// The layer: each stem's loudness on each beat in `beats` (seconds) and its body level.
    pub fn finish(self, separator: &str, beats: &[f64]) -> StemLayer {
        let block_s = self.block_len as f64 / f64::from(self.rate.max(1));
        let mut beat_lufs = Vec::with_capacity(self.stems.len());
        let mut body_lufs = Vec::with_capacity(self.stems.len());
        let mut beat_share = Vec::with_capacity(self.stems.len());
        let fall = mix_fall(&self.stems, block_s, beats);
        for (stem, m) in self.stems {
            let levels = per_beat(&m.blocks, block_s, beats);
            let body = percentile(&levels, BODY_PERCENTILE);
            beat_share.push((stem, per_beat_share(&m.blocks, block_s, beats, body, &fall)));
            body_lufs.push((stem, body));
            beat_lufs.push((stem, levels));
        }
        StemLayer {
            separator: separator.to_owned(),
            version: STEM_LAYER_VERSION,
            beats: beats_digest(beats),
            beat_lufs,
            body_lufs,
            beat_share,
        }
    }
}

/// The layer of whole stems (all four present) on `beats`.
pub fn stem_layer(
    stems: &StemAudio,
    separator: &str,
    beats: &[f64],
) -> Result<StemLayer, AnalysisError> {
    let channels = stems.stems.first().map_or(0, |(_, c)| c.len());
    let mut meter = StemMeter::new(channels, stems.sample_rate_hz);
    for (stem, ch) in &stems.stems {
        let views: Vec<&[f32]> = ch.iter().map(Vec::as_slice).collect();
        meter.push(*stem, &views)?;
    }
    Ok(meter.finish(separator, beats))
}

/// Mean power over each beat's span (moved [`ATTACK_LEAD_S`] earlier), in LUFS.
fn per_beat(blocks: &[f32], block_s: f64, beats: &[f64]) -> Vec<f32> {
    let block = |t: f64| ((t / block_s).round().max(0.0) as usize).min(blocks.len());
    (0..beats.len())
        .map(|i| {
            let end = match beats.get(i + 1) {
                Some(&e) => e,
                None if i > 0 => beats[i] + (beats[i] - beats[i - 1]),
                None => beats[i] + 0.5,
            };
            let (a, b) = (block(beats[i] - ATTACK_LEAD_S), block(end - ATTACK_LEAD_S));
            if b <= a {
                return FLOOR_LUFS;
            }
            let sum: f64 = blocks[a..b].iter().map(|p| f64::from(*p)).sum();
            lufs(sum / (b - a) as f64)
        })
        .collect()
}

/// Per 10 ms window, how far the whole mix (the stems' powers summed) has fallen under its
/// body level, dB, judged on its loudest window within [`FALL_REACH_S`] (0 to
/// [`FALL_MAX_DB`]): a fade or a quiet passage lowers every stem with it.
fn mix_fall(stems: &[(Stem, Meter)], block_s: f64, beats: &[f64]) -> Vec<f32> {
    let n = stems.iter().map(|(_, m)| m.blocks.len()).max().unwrap_or(0);
    let mut mix = vec![0f32; n];
    for (_, m) in stems {
        for (x, p) in mix.iter_mut().zip(&m.blocks) {
            *x += p;
        }
    }
    let body = percentile(&per_beat(&mix, block_s, beats), BODY_PERCENTILE);
    let windows = windows(&mix, block_s);
    let reach = (FALL_REACH_S / SHARE_WINDOW_S).round() as usize;
    (0..windows.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(reach), (i + reach + 1).min(windows.len()));
            let local = windows[a..b].iter().copied().fold(FLOOR_LUFS, f32::max);
            (body - local).clamp(0.0, FALL_MAX_DB)
        })
        .collect()
}

/// Levels of 10 ms windows of 1 ms block powers, LUFS.
fn windows(blocks: &[f32], block_s: f64) -> Vec<f32> {
    let per = ((SHARE_WINDOW_S / block_s).round() as usize).max(1);
    blocks
        .chunks(per)
        .map(|c| lufs(c.iter().map(|p| f64::from(*p)).sum::<f64>() / c.len() as f64))
        .collect()
}

/// The share of each beat's span whose 10 ms windows sound: no more than
/// [`SOUNDS_BELOW_BODY_DB`] under `body`, less what the mix has fallen there (`fall`, per
/// window); 0 for a stem whose body is silence.
fn per_beat_share(
    blocks: &[f32],
    block_s: f64,
    beats: &[f64],
    body: f32,
    fall: &[f32],
) -> Vec<f32> {
    let per = ((SHARE_WINDOW_S / block_s).round() as usize).max(1);
    let windows = windows(blocks, block_s);
    let window_s = block_s * per as f64;
    let at = |t: f64| ((t / window_s).round().max(0.0) as usize).min(windows.len());
    (0..beats.len())
        .map(|i| {
            let end = match beats.get(i + 1) {
                Some(&e) => e,
                None if i > 0 => beats[i] + (beats[i] - beats[i - 1]),
                None => beats[i] + 0.5,
            };
            let (a, b) = (at(beats[i] - ATTACK_LEAD_S), at(end - ATTACK_LEAD_S));
            if b <= a || body <= FLOOR_LUFS {
                return 0.0;
            }
            let sounding = (a..b)
                .filter(|&w| {
                    let on = body - SOUNDS_BELOW_BODY_DB - fall.get(w).copied().unwrap_or(0.0);
                    windows[w] >= on
                })
                .count();
            sounding as f32 / (b - a) as f32
        })
        .collect()
}

fn lufs(mean_square: f64) -> f32 {
    if mean_square <= 0.0 {
        return FLOOR_LUFS;
    }
    ((-0.691 + 10.0 * mean_square.log10()) as f32).max(FLOOR_LUFS)
}

/// The `q` quantile (nearest rank below) of `v`; the floor when empty.
fn percentile(v: &[f32], q: f64) -> f32 {
    if v.is_empty() {
        return FLOOR_LUFS;
    }
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    s[((s.len() - 1) as f64 * q).floor() as usize]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn sine(hz: f64, seconds: f64, sr: u32, amp: f32) -> Vec<f32> {
        (0..(seconds * f64::from(sr)) as usize)
            .map(|i| amp * (std::f64::consts::TAU * hz * i as f64 / f64::from(sr)).sin() as f32)
            .collect()
    }

    #[test]
    fn each_stem_reads_its_own_level_per_beat_in_pieces_or_whole() {
        let sr = 44_100;
        let beats: Vec<f64> = (0..8).map(|i| 0.5 * f64::from(i)).collect();
        let tone = sine(997.0, 4.0, sr, 1.0);
        let quiet = sine(997.0, 4.0, sr, 0.1);
        // The vocal sings for the second half only.
        let mut half = tone.clone();
        half[..2 * sr as usize].fill(0.0);
        let silent = vec![0.0; tone.len()];
        let stems = StemAudio {
            sample_rate_hz: sr,
            stems: vec![
                (Stem::Drums, vec![tone.clone(), tone.clone()]),
                (Stem::Bass, vec![quiet.clone(), quiet.clone()]),
                (Stem::Vocals, vec![half.clone(), half.clone()]),
                (Stem::Other, vec![silent.clone(), silent.clone()]),
            ],
        };
        let whole = stem_layer(&stems, "test:1", &beats).unwrap();
        let mut meter = StemMeter::new(2, sr);
        for (stem, ch) in &stems.stems {
            for (l, r) in ch[0].chunks(1_000).zip(ch[1].chunks(1_000)) {
                meter.push(*stem, &[l, r]).unwrap();
            }
        }
        let pieces = meter.finish("test:1", &beats);
        assert_eq!(whole, pieces);
        assert_eq!(whole.version, STEM_LAYER_VERSION);
        let drums = whole.beats(Stem::Drums).unwrap();
        assert_eq!(drums.len(), 8);
        // 997 Hz full scale in both channels reads 0 LUFS; a tenth of it -20.
        assert!(drums[1..].iter().all(|v| v.abs() < 0.2), "{drums:?}");
        let bass = whole.beats(Stem::Bass).unwrap();
        assert!(bass[1..].iter().all(|v| (v + 20.0).abs() < 0.2), "{bass:?}");
        let vocals = whole.beats(Stem::Vocals).unwrap();
        assert!(vocals[1..4].iter().all(|v| *v == FLOOR_LUFS), "{vocals:?}");
        assert!(vocals[5..].iter().all(|v| v.abs() < 0.2), "{vocals:?}");
        assert!(whole.body(Stem::Vocals).unwrap().abs() < 0.2);
        assert_eq!(whole.body(Stem::Other), Some(FLOOR_LUFS));
    }

    #[test]
    fn a_changed_channel_count_is_refused() {
        let mut m = StemMeter::new(2, 8_000);
        assert!(m.push(Stem::Drums, &[&[0.0; 10]]).is_err());
    }
}
