//! Per-beat loudness in the engine EQ's three bands (AN-01).
//!
//! Each channel at its native rate goes through the BS.1770 K-weighting stages and then the
//! engine's own three-band isolator (Linkwitz-Riley crossovers, `dj_dsp::Isolator`), so a
//! band's level here is the level the engine removes when it kills that band. The meter is fed
//! the file in pieces as it decodes (PF-02) and keeps only the power of each band per
//! [`BLOCK_S`] block; beats are known later and add up their blocks.

use dj_dsp::{Biquad, Isolator, k_weighting};

use crate::traits::AnalysisError;

/// Levels below this read as silence, LUFS.
const FLOOR_LUFS: f32 = -70.0;
/// Resolution of the stored band powers, seconds: beat edges land within half of it.
const BLOCK_S: f64 = 0.001;
/// A beat's span starts this long before its grid time, seconds, so its attack (which the grid
/// places within a few milliseconds) lies wholly inside it, never split at an edge.
pub(crate) const ATTACK_LEAD_S: f64 = 0.010;

/// One channel's weighting and band split.
struct Channel {
    shelf: Biquad,
    high_pass: Biquad,
    iso: Isolator,
}

/// Streams a file's channels into band powers per block.
pub(crate) struct BandMeter {
    channels: Vec<Channel>,
    rate: u32,
    block_len: usize,
    /// Samples of the current block taken so far.
    filled: usize,
    /// Band power summed over channels in the current block.
    acc: [f64; 3],
    /// Mean band power (channels summed) of each finished block.
    blocks: Vec<[f32; 3]>,
}

impl BandMeter {
    /// A meter for `channels` channels at `rate`, splitting at `low_mid_hz` and `mid_high_hz`.
    pub(crate) fn new(channels: usize, rate: u32, low_mid_hz: f64, mid_high_hz: f64) -> Self {
        let sr = f64::from(rate.max(1));
        let (shelf, high_pass) = k_weighting(sr);
        Self {
            channels: (0..channels)
                .map(|_| Channel {
                    shelf: Biquad::new(shelf),
                    high_pass: Biquad::new(high_pass),
                    iso: Isolator::new(low_mid_hz, mid_high_hz, sr),
                })
                .collect(),
            rate,
            block_len: ((BLOCK_S * sr).round() as usize).max(1),
            filled: 0,
            acc: [0.0; 3],
            blocks: Vec::new(),
        }
    }

    /// Takes the next piece (planar, one slice per channel, as many as the meter was made for).
    pub(crate) fn push(&mut self, piece: &[&[f32]]) -> Result<(), AnalysisError> {
        if piece.len() != self.channels.len() {
            return Err(AnalysisError::Failed(
                "band meter: the channel count changed mid-stream".to_owned(),
            ));
        }
        let frames = piece.first().map_or(0, |c| c.len());
        for i in 0..frames {
            for (ch, samples) in self.channels.iter_mut().zip(piece) {
                let x = f64::from(samples.get(i).copied().unwrap_or(0.0));
                let y = ch.high_pass.tick(ch.shelf.tick(x));
                let (lo, mid, hi) = ch.iso.split(y as f32);
                self.acc[0] += f64::from(lo) * f64::from(lo);
                self.acc[1] += f64::from(mid) * f64::from(mid);
                self.acc[2] += f64::from(hi) * f64::from(hi);
            }
            self.filled += 1;
            if self.filled == self.block_len {
                let n = self.block_len as f64;
                self.blocks.push(self.acc.map(|p| (p / n) as f32));
                self.acc = [0.0; 3];
                self.filled = 0;
            }
        }
        Ok(())
    }

    /// The finished band powers.
    pub(crate) fn finish(self) -> BandBlocks {
        BandBlocks {
            block_s: self.block_len as f64 / f64::from(self.rate.max(1)),
            blocks: self.blocks,
        }
    }
}

/// Band powers per block of a whole file.
pub(crate) struct BandBlocks {
    block_s: f64,
    blocks: Vec<[f32; 3]>,
}

impl BandBlocks {
    /// Loudness of each beat in the low, mid and high bands, LUFS (K-weighted mean square over
    /// the beat, channels summed). Beat `i` spans `beats[i]` to `beats[i + 1]`, both moved
    /// [`ATTACK_LEAD_S`] earlier; the last one spans the period before it. Same length as
    /// `beats`.
    pub(crate) fn per_beat(&self, beats: &[f64]) -> Vec<[f32; 3]> {
        let n = beats.len();
        let block = |t: f64| ((t / self.block_s).round().max(0.0) as usize).min(self.blocks.len());
        (0..n)
            .map(|i| {
                let end = match beats.get(i + 1) {
                    Some(&e) => e,
                    None if i > 0 => beats[i] + (beats[i] - beats[i - 1]),
                    None => beats[i] + 0.5,
                };
                let (a, b) = (block(beats[i] - ATTACK_LEAD_S), block(end - ATTACK_LEAD_S));
                if b <= a {
                    return [FLOOR_LUFS; 3];
                }
                let mut sum = [0.0f64; 3];
                for p in &self.blocks[a..b] {
                    for (s, v) in sum.iter_mut().zip(p) {
                        *s += f64::from(*v);
                    }
                }
                sum.map(|s| lufs(s / (b - a) as f64))
            })
            .collect()
    }
}

fn lufs(mean_square: f64) -> f32 {
    if mean_square <= 0.0 {
        return FLOOR_LUFS;
    }
    ((-0.691 + 10.0 * mean_square.log10()) as f32).max(FLOOR_LUFS)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn sine(hz: f64, seconds: f64, sr: u32) -> Vec<f32> {
        (0..(seconds * f64::from(sr)) as usize)
            .map(|i| (std::f64::consts::TAU * hz * i as f64 / f64::from(sr)).sin() as f32)
            .collect()
    }

    /// Feeds a stereo signal in pieces of 1,000 frames.
    fn measure(left: &[f32], right: &[f32], sr: u32, beats: &[f64]) -> Vec<[f32; 3]> {
        let mut m = BandMeter::new(2, sr, 250.0, 4_000.0);
        for (l, r) in left.chunks(1_000).zip(right.chunks(1_000)) {
            m.push(&[l, r]).unwrap();
        }
        m.finish().per_beat(beats)
    }

    #[test]
    fn a_tone_lands_in_its_own_band_at_its_loudness() {
        let sr = 48_000;
        let beats: Vec<f64> = (0..8).map(|i| 0.5 * f64::from(i)).collect();
        // 997 Hz full scale in both channels reads 0 LUFS (BS.1770), all of it in the mid band.
        let x = sine(997.0, 4.0, sr);
        let bands = measure(&x, &x, sr, &beats);
        assert_eq!(bands.len(), 8);
        for b in &bands[1..] {
            assert!((b[1] - 0.0).abs() < 0.2, "{b:?}");
            assert!(b[0] < -40.0 && b[2] < -40.0, "{b:?}");
        }
        // 60 Hz lands in the low band, 8 kHz (an octave above the crossover, where the
        // fourth-order slope has fallen about 24 dB) in the high band.
        let low = sine(60.0, 4.0, sr);
        let bands = measure(&low, &low, sr, &beats);
        assert!(bands[4][0] > bands[4][1] + 20.0, "{:?}", bands[4]);
        let high = sine(8_000.0, 4.0, sr);
        let bands = measure(&high, &high, sr, &beats);
        assert!(bands[4][2] > bands[4][1] + 20.0, "{:?}", bands[4]);
    }

    #[test]
    fn silence_reads_the_floor_and_beats_past_the_end_are_empty() {
        let sr = 8_000;
        let bands = measure(&[0.0; 8_000], &[0.0; 8_000], sr, &[0.0, 0.5, 2.0]);
        assert_eq!(bands, vec![[FLOOR_LUFS; 3]; 3]);
    }

    #[test]
    fn a_changed_channel_count_is_refused() {
        let mut m = BandMeter::new(2, 8_000, 250.0, 4_000.0);
        assert!(m.push(&[&[0.0; 10]]).is_err());
    }
}
