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
    /// Its notes per frame (TX-07): the vocal, bass and music stems only.
    notes: Option<NoteMeter>,
}

/// FFT size of the notes per beat (TX-07), at the stems' own rate: as the mix's chroma (AN-05).
const NOTES_N_FFT: usize = 8192;
/// Hop between note frames, samples.
const NOTES_HOP: usize = 2048;
/// Lowest frequency counted in the notes, Hz (as the mix's chroma).
const NOTES_MIN_HZ: f64 = 65.0;
/// Highest frequency counted in the notes, Hz.
const NOTES_MAX_HZ: f64 = 2100.0;
/// A beat as full as this quantile of the beats' loudest pitch class reads 255 (as AN-05).
const NOTES_FULL_QUANTILE: f64 = 0.95;

/// A stem's chroma per frame, streamed (TX-07): the same frames as the mix's chroma (centred
/// on `i × hop`, Hann window, a triangular kernel a semitone wide, square-root compressed),
/// without the harmonic-percussive split (the stem is one part already) or a tuning offset.
struct NoteMeter {
    fft: std::sync::Arc<dyn realfft::RealToComplex<f32>>,
    window: Vec<f32>,
    /// `(bin, pitch class, weight)`.
    mapping: Vec<(usize, usize, f32)>,
    /// Mono samples from absolute sample `start` on (negative: the zeros before the start).
    pending: Vec<f32>,
    start: i64,
    /// Samples taken in.
    taken: usize,
    frames: Vec<[f32; 12]>,
    input: Vec<f32>,
    output: Vec<realfft::num_complex::Complex32>,
}

impl NoteMeter {
    fn new(rate: u32) -> Self {
        let mut planner = realfft::RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(NOTES_N_FFT);
        let sr = f64::from(rate.max(1));
        let bin_hz = |b: usize| b as f64 * sr / NOTES_N_FFT as f64;
        let mapping = (1..=NOTES_N_FFT / 2)
            .filter_map(|b| {
                let hz = bin_hz(b);
                if !(NOTES_MIN_HZ..=NOTES_MAX_HZ).contains(&hz) {
                    return None;
                }
                let midi = 69.0 + 12.0 * (hz / 440.0).log2();
                let nearest = midi.round();
                let w = (1.0 - 2.0 * (midi - nearest).abs()).max(0.0) as f32;
                (w > 0.0).then(|| (b, (nearest as i64).rem_euclid(12) as usize, w))
            })
            .collect();
        let half = NOTES_N_FFT / 2;
        Self {
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            fft,
            window: crate::signal::hann(NOTES_N_FFT),
            mapping,
            pending: vec![0.0; half],
            start: -(half as i64),
            taken: 0,
            frames: Vec::new(),
        }
    }

    fn push(&mut self, mono: impl Iterator<Item = f32>) {
        let before = self.pending.len();
        self.pending.extend(mono);
        self.taken += self.pending.len() - before;
        self.run();
    }

    /// Computes every frame the pending samples cover.
    fn run(&mut self) {
        let half = (NOTES_N_FFT / 2) as i64;
        loop {
            let centre = (self.frames.len() * NOTES_HOP) as i64;
            let from = centre - half;
            let end = self.start + self.pending.len() as i64;
            if from + NOTES_N_FFT as i64 > end {
                return;
            }
            let at = (from - self.start) as usize;
            for (i, slot) in self.input.iter_mut().enumerate() {
                *slot = self.pending[at + i] * self.window[i];
            }
            // The FFT only fails on mismatched buffer lengths, which cannot happen here.
            let _ = self.fft.process(&mut self.input, &mut self.output);
            let mut c = [0f32; 12];
            for &(b, pc, w) in &self.mapping {
                c[pc] += self.output[b].norm().sqrt() * w;
            }
            self.frames.push(c);
            // Keep from the next frame's first sample on.
            let next_from = from + NOTES_HOP as i64;
            let drop = (next_from - self.start).clamp(0, self.pending.len() as i64) as usize;
            self.pending.drain(..drop);
            self.start += drop as i64;
        }
    }

    /// Every frame, the last ones over zeros after the end: as many as the mix's walk gives.
    fn finish(mut self) -> Vec<[f32; 12]> {
        let total = self.taken / NOTES_HOP + 1;
        while self.frames.len() < total {
            let need = NOTES_N_FFT;
            self.pending.extend(std::iter::repeat_n(0.0, need));
            self.run();
        }
        self.frames.truncate(total);
        self.frames
    }
}

/// Mean chroma over each beat (its frames from its time to the next beat's), scaled across the
/// track to bytes ([`NOTES_FULL_QUANTILE`]).
fn notes_per_beat(frames: &[[f32; 12]], frame_s: f64, beats: &[f64]) -> Vec<[u8; 12]> {
    if frames.is_empty() {
        return vec![[0; 12]; beats.len()];
    }
    let at = |t: f64| ((t / frame_s).round().max(0.0) as usize).min(frames.len() - 1);
    let sums: Vec<[f32; 12]> = (0..beats.len())
        .map(|i| {
            let t = beats[i];
            let end = beats
                .get(i + 1)
                .copied()
                .unwrap_or_else(|| t + (t - beats[i.saturating_sub(1)]).max(0.1));
            let (a, b) = (at(t), at(end).max(at(t) + 1));
            let mut c = [0f32; 12];
            for f in frames.iter().take(b.min(frames.len())).skip(a) {
                for (o, v) in c.iter_mut().zip(f) {
                    *o += v;
                }
            }
            let n = (b - a).max(1) as f32;
            c.map(|v| v / n)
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
                            notes: (s != Stem::Drums).then(|| NoteMeter::new(rate)),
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
        if let Some(n) = m.notes.as_mut() {
            let k = piece.len().max(1) as f32;
            n.push((0..frames).map(|i| piece.iter().map(|c| c[i]).sum::<f32>() / k));
        }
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
        let frame_s = NOTES_HOP as f64 / f64::from(self.rate.max(1));
        let (mut vocal, mut music): (Vec<[f32; 12]>, Vec<[f32; 12]>) = (Vec::new(), Vec::new());
        for (stem, m) in self.stems {
            if let Some(n) = m.notes {
                let frames = n.finish();
                match stem {
                    Stem::Vocals => vocal = frames,
                    _ if music.is_empty() => music = frames,
                    _ => {
                        for (x, y) in music.iter_mut().zip(&frames) {
                            for (a, b) in x.iter_mut().zip(y) {
                                *a += b;
                            }
                        }
                    }
                }
            }
            let m = Meter { notes: None, ..m };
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
            vocal_notes: notes_per_beat(&vocal, frame_s, beats),
            music_notes: notes_per_beat(&music, frame_s, beats),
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
    fn the_vocal_and_music_notes_name_their_pitch_classes_in_pieces_or_whole() {
        let sr = 44_100;
        let beats: Vec<f64> = (0..8).map(|i| 0.5 * f64::from(i)).collect();
        // The vocal sings A (440 Hz), the bass C (130.8 Hz), the music E (329.6 Hz); the
        // drums' tone is not counted.
        let a = sine(440.0, 4.0, sr, 0.3);
        let c = sine(130.81, 4.0, sr, 0.3);
        let e = sine(329.63, 4.0, sr, 0.3);
        let fs = sine(185.0, 4.0, sr, 0.3);
        let stems = StemAudio {
            sample_rate_hz: sr,
            stems: vec![
                (Stem::Drums, vec![fs.clone(), fs.clone()]),
                (Stem::Bass, vec![c.clone(), c.clone()]),
                (Stem::Vocals, vec![a.clone(), a.clone()]),
                (Stem::Other, vec![e.clone(), e.clone()]),
            ],
        };
        let whole = stem_layer(&stems, "test:1", &beats).unwrap();
        let mut meter = StemMeter::new(2, sr);
        for (stem, ch) in &stems.stems {
            for (l, r) in ch[0].chunks(777).zip(ch[1].chunks(777)) {
                meter.push(*stem, &[l, r]).unwrap();
            }
        }
        assert_eq!(whole, meter.finish("test:1", &beats));
        assert_eq!(whole.vocal_notes.len(), 8);
        assert_eq!(whole.music_notes.len(), 8);
        let loudest = |n: &[u8; 12]| (0..12).max_by_key(|&i| n[i]).unwrap();
        for (v, m) in whole.vocal_notes[1..7].iter().zip(&whole.music_notes[1..7]) {
            assert_eq!(loudest(v), 9, "{v:?}");
            assert!(v[6] < 40 && v[0] < 40, "{v:?}");
            // E and C sound (the bass's low C spreads over its neighbours at this FFT size);
            // F sharp (the drums') does not.
            assert_eq!(loudest(m), 4, "{m:?}");
            assert!(m[0] > 64 && m[6] < 40 && m[0] > 3 * m[6], "{m:?}");
        }
    }

    #[test]
    fn a_changed_channel_count_is_refused() {
        let mut m = StemMeter::new(2, 8_000);
        assert!(m.push(Stem::Drums, &[&[0.0; 10]]).is_err());
    }
}
