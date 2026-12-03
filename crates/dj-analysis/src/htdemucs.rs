//! The `htdemucs` splitter on rten: research-only weights, personal build only (ADR 0024).
//!
//! The ONNX graph (`HRSadeghi/demucs-onnx`, MIT) holds the network only, cut at the complex
//! boundary. Everything else is here, in Rust: the short-time transform in the "channels as
//! complex" layout the model was trained with, its inverse, the global normalisation, the
//! 7.8 s chunks with a quarter overlap and demucs' triangular cross-fade between them. The
//! signal code is ported from the same project's host code (MIT, Copyright (c) 2026 Hamidreza
//! Sadeghi; `models/licenses/demucs-onnx-MIT.txt`), which reproduces demucs'
//! `apply_model(split=True, overlap=0.25, shifts=0)`.
//!
//! Output is finalised front to back: memory is the model, one chunk and the stems asked for.
//! Inference runs on its own rten thread pool of a fixed size, so two runs with the same
//! thread count give the same stems.

use std::borrow::Cow;
use std::sync::Arc;

use dj_core::decode::DecodedAudio;
use dj_core::stems::{SeparatorDeclaration, SeparatorGrade, Stem, StemAudio};
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use rten::{Model, NodeId, RunOptions, ThreadPool, ValueView};

use crate::models::ModelStore;
use crate::signal::resample_owned;
use crate::traits::{AnalysisError, StemSeparator};

/// Manifest name of the weights (`models/MANIFEST.research.toml`).
pub const MODEL_NAME: &str = "htdemucs";

/// Version of this host code. Part of the separator id: bump it when the stems change for the
/// same weights.
pub const SEPARATOR_VERSION: u32 = 1;

/// The model's sample rate.
pub const SAMPLE_RATE_HZ: u32 = 44_100;
/// Samples per chunk (7.8 s), fixed by the exported graph.
const SEGMENT: usize = 343_980;
const CHANNELS: usize = 2;
const NFFT: usize = 4096;
const HOP: usize = 1024;
/// The model's output order.
const SOURCES: [Stem; 4] = [Stem::Drums, Stem::Bass, Stem::Other, Stem::Vocals];
/// Share of a chunk that overlaps the next (demucs' default).
const OVERLAP: f64 = 0.25;

/// Receives each finished piece of the stems: per stem, its left and right samples.
pub type StemSink<'a> = dyn FnMut(&[(Stem, [&[f32]; 2])]) -> Result<(), AnalysisError> + 'a;

/// The `htdemucs` separator.
pub struct HtDemucs {
    model: Model,
    mix_id: NodeId,
    mag_id: NodeId,
    spec_id: NodeId,
    wav_id: NodeId,
    pool: Arc<ThreadPool>,
    threads: usize,
    hash_prefix: String,
    spectro: Spectrogram,
    weight: Vec<f32>,
}

impl HtDemucs {
    /// Loads the weights through `store`, which refuses them unless research models are
    /// allowed, and runs inference on `threads` threads (at least one).
    pub fn load(store: &ModelStore, threads: usize) -> Result<Self, AnalysisError> {
        let path = store.verified_path(MODEL_NAME)?;
        let hash_prefix: String = store
            .entry(MODEL_NAME)
            .map(|e| e.sha256.chars().take(8).collect())
            .unwrap_or_default();
        let model = Model::load_file(&path)
            .map_err(|e| AnalysisError::ModelUnavailable(format!("{}: {e}", path.display())))?;
        let node = |name: &str| {
            model
                .find_node(name)
                .ok_or_else(|| AnalysisError::ModelUnavailable(format!("{MODEL_NAME}: no {name}")))
        };
        let threads = threads.max(1);
        Ok(Self {
            mix_id: node("mix")?,
            mag_id: node("mag")?,
            spec_id: node("spec")?,
            wav_id: node("wav")?,
            model,
            pool: Arc::new(ThreadPool::with_num_threads(threads)),
            threads,
            hash_prefix,
            spectro: Spectrogram::new(NFFT, HOP, SEGMENT),
            weight: transition_weight(SEGMENT),
        })
    }

    /// The inference thread count.
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Separates `audio` and keeps the stems in `wanted` (in that order), at the file's own
    /// sample rate. `progress(done, total)` is called after each chunk. Holds the whole output;
    /// [`HtDemucs::separate_into`] streams it instead.
    pub fn separate_stems(
        &mut self,
        audio: &DecodedAudio,
        wanted: &[Stem],
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<StemAudio, AnalysisError> {
        let rate = audio.sample_rate_hz;
        let frames_in = audio.frames();
        let mut out: Vec<(Stem, [Vec<f32>; CHANNELS])> = Vec::new();
        self.separate_into(
            audio,
            wanted,
            &mut |pieces| {
                for (stem, [l, r]) in pieces {
                    match out.iter_mut().find(|(s, _)| s == stem) {
                        Some((_, [ol, or])) => {
                            ol.extend_from_slice(l);
                            or.extend_from_slice(r);
                        }
                        None => out.push((*stem, [l.to_vec(), r.to_vec()])),
                    }
                }
                Ok(())
            },
            progress,
        )?;
        // Back to the file's rate and length, so stored stems line up with the decoded file.
        let mut result = Vec::with_capacity(out.len());
        for (stem, [l, r]) in out {
            let mut channels = Vec::with_capacity(audio.channels.len());
            for ch in [l, r] {
                let mut back = resample_owned(ch, SAMPLE_RATE_HZ, rate)?;
                back.resize(frames_in, 0.0);
                channels.push(back);
            }
            fit_channels(&mut channels, audio.channels.len(), frames_in);
            result.push((stem, channels));
        }
        Ok(StemAudio {
            sample_rate_hz: rate,
            stems: result,
        })
    }

    /// Separates `audio`, handing each finished piece of the stems in `wanted` to `sink` front
    /// to back, at the model's rate ([`SAMPLE_RATE_HZ`]) and in stereo: for a file at that
    /// rate the pieces add up to its length exactly. Memory is the model, one chunk and the
    /// file; nothing grows with the output.
    pub fn separate_into(
        &mut self,
        audio: &DecodedAudio,
        wanted: &[Stem],
        sink: &mut StemSink<'_>,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<(), AnalysisError> {
        let rate = audio.sample_rate_hz;
        if audio.frames() == 0 || audio.channels.is_empty() {
            return Err(AnalysisError::TooShort { seconds: 0.0 });
        }
        // Stereo at the model's rate: mono is doubled, extra channels are dropped. At the
        // model's rate the file's own buffers are read, not copied.
        let left = &audio.channels[0];
        let right = audio.channels.get(1).unwrap_or(left);
        let mix = [to_model(left, rate)?, to_model(right, rate)?];
        let samples = mix[0].len().min(mix[1].len());
        let keep: Vec<(usize, Stem)> = wanted
            .iter()
            .filter_map(|w| SOURCES.iter().position(|s| s == w).map(|i| (i, *w)))
            .collect();

        let (mean, gain) = reference_stats(&mix, samples);
        let stride = (((1.0 - OVERLAP) * SEGMENT as f64) as usize).max(1);
        let chunks = samples.div_ceil(stride);
        let planes = SOURCES.len() * CHANNELS;
        let mut acc = OverlapAdd::new(planes, SEGMENT);
        let mut chunk_mix = vec![0f32; CHANNELS * SEGMENT];
        let mut mag = vec![0f32; 2 * CHANNELS * self.spectro.freq_bins * self.spectro.frames];
        let mut stems = vec![0f32; planes * SEGMENT];
        let mut ready = Vec::new();
        let mut piece: Vec<[Vec<f32>; CHANNELS]> =
            keep.iter().map(|_| Default::default()).collect();
        for chunk in 0..chunks {
            let offset = chunk * stride;
            let length = (samples - offset).min(SEGMENT);
            let delta = SEGMENT - length;
            // Short chunks are centred, as demucs does it.
            let start = offset as isize - (delta / 2) as isize;
            chunk_mix.fill(0.0);
            for (c, channel) in mix.iter().enumerate() {
                let dst = &mut chunk_mix[c * SEGMENT..(c + 1) * SEGMENT];
                for (i, d) in dst.iter_mut().enumerate() {
                    let at = start + i as isize;
                    if at >= 0 && (at as usize) < samples {
                        *d = (channel[at as usize] - mean) / gain;
                    }
                }
            }
            self.spectro.forward(&chunk_mix, CHANNELS, &mut mag);
            self.infer(&chunk_mix, &mag, &mut stems)?;
            acc.add(offset, &stems, SEGMENT, delta / 2, length, &self.weight);
            let upto = samples.min(offset + stride);
            let count = acc.flush(upto, &mut ready);
            for (k, (source, _)) in keep.iter().enumerate() {
                for (c, buf) in piece[k].iter_mut().enumerate() {
                    let row = &ready[(source * CHANNELS + c) * count..][..count];
                    buf.clear();
                    buf.extend(row.iter().map(|v| v * gain + mean));
                }
            }
            let views: Vec<(Stem, [&[f32]; CHANNELS])> = keep
                .iter()
                .zip(&piece)
                .map(|((_, stem), [l, r])| (*stem, [l.as_slice(), r.as_slice()]))
                .collect();
            sink(&views)?;
            progress(chunk + 1, chunks);
        }
        Ok(())
    }

    /// One chunk through the network: `stems` gets `[source][channel][SEGMENT]`, the inverse
    /// transform of the spectral branch plus the waveform branch.
    fn infer(&self, mix: &[f32], mag: &[f32], stems: &mut [f32]) -> Result<(), AnalysisError> {
        let fail = |e: &dyn std::fmt::Display| AnalysisError::Failed(format!("{MODEL_NAME}: {e}"));
        let mix_view =
            ValueView::from_shape(&[1, CHANNELS, SEGMENT][..], mix).map_err(|e| fail(&e))?;
        let mag_view = ValueView::from_shape(
            &[1, 2 * CHANNELS, self.spectro.freq_bins, self.spectro.frames][..],
            mag,
        )
        .map_err(|e| fail(&e))?;
        let opts = RunOptions::default().with_thread_pool(Some(self.pool.clone()));
        let outputs = self
            .model
            .run(
                vec![
                    (self.mix_id, mix_view.into()),
                    (self.mag_id, mag_view.into()),
                ],
                &[self.spec_id, self.wav_id],
                Some(opts),
            )
            .map_err(|e| fail(&e))?;
        let mut outputs = outputs.into_iter();
        let (Some(spec), Some(wav)) = (outputs.next(), outputs.next()) else {
            return Err(fail(&"missing outputs"));
        };
        let spec = spec
            .into_tensor::<f32>()
            .ok_or_else(|| fail(&"spec is not f32"))?
            .into_data();
        let wav = wav
            .into_tensor::<f32>()
            .ok_or_else(|| fail(&"wav is not f32"))?
            .into_data();
        let spec_len = SOURCES.len() * 2 * CHANNELS * self.spectro.freq_bins * self.spectro.frames;
        if spec.len() != spec_len || wav.len() != stems.len() {
            return Err(fail(&format!(
                "output sizes {} and {}, expected {spec_len} and {}",
                spec.len(),
                wav.len(),
                stems.len()
            )));
        }
        if spec.iter().any(|v| !v.is_finite()) {
            return Err(fail(&"non-finite output"));
        }
        self.spectro.inverse(&spec, SOURCES.len() * CHANNELS, stems);
        for (s, w) in stems.iter_mut().zip(&wav) {
            *s += w;
        }
        Ok(())
    }
}

impl StemSeparator for HtDemucs {
    fn id(&self) -> String {
        format!("{MODEL_NAME}:{}:{SEPARATOR_VERSION}", self.hash_prefix)
    }

    fn declaration(&self) -> SeparatorDeclaration {
        SeparatorDeclaration {
            stems: Stem::ALL.to_vec(),
            grade: SeparatorGrade::Playback,
            may_ship: false,
        }
    }

    fn separate(&mut self, audio: &DecodedAudio) -> Result<StemAudio, AnalysisError> {
        self.separate_stems(audio, &Stem::ALL, &mut |_, _| {})
    }
}

/// A mono file gets a mono stem; extra channels get silence.
fn fit_channels(channels: &mut Vec<Vec<f32>>, count: usize, frames: usize) {
    channels.truncate(count);
    while channels.len() < count {
        channels.push(vec![0.0; frames]);
    }
}

/// A channel at the model's rate: the file's own buffer when the rates match.
fn to_model(channel: &[f32], rate: u32) -> Result<Cow<'_, [f32]>, AnalysisError> {
    if rate == SAMPLE_RATE_HZ {
        Ok(Cow::Borrowed(channel))
    } else {
        Ok(Cow::Owned(resample_owned(
            channel.to_vec(),
            rate,
            SAMPLE_RATE_HZ,
        )?))
    }
}

/// demucs normalises by the mean and standard deviation of the whole track's mono downmix.
fn reference_stats(mix: &[Cow<'_, [f32]>; CHANNELS], samples: usize) -> (f32, f32) {
    let (mut sum, mut squares) = (0.0f64, 0.0f64);
    for i in 0..samples {
        let v = mix.iter().map(|c| f64::from(c[i])).sum::<f64>() / CHANNELS as f64;
        sum += v;
        squares += v * v;
    }
    let n = samples.max(1) as f64;
    let mean = sum / n;
    let variance = (squares / n - mean * mean).max(0.0);
    (mean as f32, variance.sqrt() as f32 + 1e-8)
}

/// demucs' triangular cross-fade: up over the first half of a chunk, down over the second.
fn transition_weight(segment: usize) -> Vec<f32> {
    let w: Vec<f32> = (0..segment)
        .map(|i| {
            if i < segment / 2 {
                (i + 1) as f32
            } else {
                (segment - i) as f32
            }
        })
        .collect();
    let peak = w.iter().copied().fold(f32::MIN, f32::max);
    w.into_iter().map(|v| v / peak).collect()
}

/// Weighted overlap-add over a window that slides with the input: memory is one chunk.
struct OverlapAdd {
    planes: usize,
    capacity: usize,
    base: usize,
    acc: Vec<f32>,
    weight: Vec<f32>,
}

impl OverlapAdd {
    fn new(planes: usize, capacity: usize) -> Self {
        Self {
            planes,
            capacity,
            base: 0,
            acc: vec![0.0; planes * capacity],
            weight: vec![0.0; capacity],
        }
    }

    /// Adds `count` samples of each plane of `block` (planes `stride` apart, starting at
    /// `trim` within each) at absolute sample `offset`, under `weight[..count]`.
    fn add(
        &mut self,
        offset: usize,
        block: &[f32],
        stride: usize,
        trim: usize,
        count: usize,
        weight: &[f32],
    ) {
        let start = offset.saturating_sub(self.base);
        let count = count.min(self.capacity.saturating_sub(start));
        for plane in 0..self.planes {
            let src = &block[plane * stride + trim..][..count];
            let dst = &mut self.acc[plane * self.capacity + start..][..count];
            for ((d, s), w) in dst.iter_mut().zip(src).zip(&weight[..count]) {
                *d += s * w;
            }
        }
        for (sum, w) in self.weight[start..start + count]
            .iter_mut()
            .zip(&weight[..count])
        {
            *sum += w;
        }
    }

    /// Finalises everything before absolute sample `upto` into `out` (`planes` rows of the
    /// returned length).
    fn flush(&mut self, upto: usize, out: &mut Vec<f32>) -> usize {
        if upto <= self.base {
            out.clear();
            return 0;
        }
        let count = (upto - self.base).min(self.capacity);
        out.resize(self.planes * count, 0.0);
        for plane in 0..self.planes {
            let src = &self.acc[plane * self.capacity..][..count];
            let dst = &mut out[plane * count..][..count];
            for ((d, a), w) in dst.iter_mut().zip(src).zip(&self.weight[..count]) {
                *d = if *w > 0.0 { a / w } else { 0.0 };
            }
        }
        let keep = self.capacity - count;
        for plane in 0..self.planes {
            let row = &mut self.acc[plane * self.capacity..][..self.capacity];
            row.copy_within(count.., 0);
            row[keep..].fill(0.0);
        }
        self.weight.copy_within(count.., 0);
        self.weight[keep..].fill(0.0);
        self.base += count;
        count
    }
}

/// numpy and torch `reflect` padding: `out[-1] == in[1]`.
fn reflect_pad(input: &[f32], left: usize, right: usize, out: &mut [f32]) {
    let n = input.len();
    for i in 0..left {
        out[i] = input[left - i];
    }
    out[left..left + n].copy_from_slice(input);
    for i in 0..right {
        out[left + n + i] = input[n - 2 - i];
    }
}

/// `HTDemucs._spec` and `_ispec` for one chunk length: reflect-pad by `3 * hop / 2`, a
/// centred, normalised STFT with a periodic Hann window, the Nyquist bin and two frames at
/// each end dropped; and the inverse.
struct Spectrogram {
    nfft: usize,
    hop: usize,
    length: usize,
    freq_bins: usize,
    frames: usize,
    pad: usize,
    right_pad: usize,
    padded: usize,
    total_samples: usize,
    trim: usize,
    window: Vec<f32>,
    envelope: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
}

impl Spectrogram {
    fn new(nfft: usize, hop: usize, length: usize) -> Self {
        let freq_bins = nfft / 2;
        let frames = length.div_ceil(hop);
        let pad = hop / 2 * 3;
        let right_pad = pad + frames * hop - length;
        let padded = length + pad + right_pad;
        let total_frames = 1 + padded / hop;
        let total_samples = nfft + hop * (total_frames - 1);
        let window: Vec<f32> = (0..nfft)
            .map(|i| {
                (0.5 * (1.0 - (2.0 * std::f64::consts::PI * i as f64 / nfft as f64).cos())) as f32
            })
            .collect();
        let mut envelope = vec![0f32; total_samples];
        for t in 0..total_frames {
            for (j, w) in window.iter().enumerate() {
                envelope[t * hop + j] += w * w;
            }
        }
        let mut planner = RealFftPlanner::<f32>::new();
        Self {
            nfft,
            hop,
            length,
            freq_bins,
            frames,
            pad,
            right_pad,
            padded,
            total_samples,
            trim: nfft / 2 + pad,
            window,
            envelope,
            forward: planner.plan_fft_forward(nfft),
            inverse: planner.plan_fft_inverse(nfft),
        }
    }

    /// `mix`: `[planes][length]` -> `out`: `[2 * planes][F][T]` (real and imaginary planes).
    fn forward(&self, mix: &[f32], planes: usize, out: &mut [f32]) {
        let (f_bins, frames) = (self.freq_bins, self.frames);
        let scale = 1.0 / (self.nfft as f32).sqrt();
        let mut inner = vec![0f32; self.padded];
        let mut centred = vec![0f32; self.padded + self.nfft];
        let mut frame = self.forward.make_input_vec();
        let mut spectrum = self.forward.make_output_vec();
        let mut scratch = self.forward.make_scratch_vec();
        for p in 0..planes {
            reflect_pad(
                &mix[p * self.length..(p + 1) * self.length],
                self.pad,
                self.right_pad,
                &mut inner,
            );
            reflect_pad(&inner, self.nfft / 2, self.nfft / 2, &mut centred);
            let (re_plane, im_plane) = {
                let base = 2 * p * f_bins * frames;
                (base, base + f_bins * frames)
            };
            for t in 0..frames {
                // Frames 0 and 1 are dropped by demucs: start two hops in.
                let at = (t + 2) * self.hop;
                for (j, x) in frame.iter_mut().enumerate() {
                    *x = centred[at + j] * self.window[j];
                }
                // The lengths are fixed by construction, so this cannot fail.
                let _ = self
                    .forward
                    .process_with_scratch(&mut frame, &mut spectrum, &mut scratch);
                for (f, z) in spectrum.iter().take(f_bins).enumerate() {
                    out[re_plane + f * frames + t] = z.re * scale;
                    out[im_plane + f * frames + t] = z.im * scale;
                }
            }
        }
    }

    /// `spec`: `[items][2][F][T]` (one real and one imaginary plane per item) ->
    /// `out`: `[items][length]`.
    fn inverse(&self, spec: &[f32], items: usize, out: &mut [f32]) {
        let (f_bins, frames) = (self.freq_bins, self.frames);
        // realfft's inverse is unnormalised: 1/n, then demucs' sqrt(n).
        let scale = 1.0 / (self.nfft as f32).sqrt();
        let mut acc = vec![0f32; self.total_samples];
        let mut spectrum = self.inverse.make_input_vec();
        let mut frame = self.inverse.make_output_vec();
        let mut scratch = self.inverse.make_scratch_vec();
        for item in 0..items {
            acc.fill(0.0);
            let base = 2 * item * f_bins * frames;
            for t in 0..frames {
                for (f, z) in spectrum.iter_mut().enumerate() {
                    *z = if f < f_bins {
                        Complex32::new(
                            spec[base + f * frames + t],
                            spec[base + (f_bins + f) * frames + t],
                        )
                    } else {
                        Complex32::new(0.0, 0.0)
                    };
                }
                // The DC bin's imaginary part must be zero for a real inverse.
                spectrum[0].im = 0.0;
                let _ = self
                    .inverse
                    .process_with_scratch(&mut spectrum, &mut frame, &mut scratch);
                let at = (t + 2) * self.hop;
                for (j, x) in frame.iter().enumerate() {
                    acc[at + j] += x * scale * self.window[j];
                }
            }
            let dst = &mut out[item * self.length..(item + 1) * self.length];
            for (i, d) in dst.iter_mut().enumerate() {
                *d = acc[self.trim + i] / self.envelope[self.trim + i];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transform_inverts() {
        // A short geometry with the model's quirks (reflect padding, dropped frames and bin).
        let length = 20_000;
        let spectro = Spectrogram::new(NFFT, HOP, length);
        let signal: Vec<f32> = (0..2 * length)
            .map(|i| (i as f32 * 0.013).sin() * 0.5 + (i as f32 * 0.0007).cos() * 0.3)
            .collect();
        let mut spec = vec![0f32; 2 * 2 * spectro.freq_bins * spectro.frames];
        spectro.forward(&signal, 2, &mut spec);
        let mut back = vec![0f32; 2 * length];
        spectro.inverse(&spec, 2, &mut back);
        // Inside, away from the frames demucs drops at each end (as it does, they are put
        // back as zeros); the dropped Nyquist bin carries nothing at these frequencies.
        let worst = (0..2)
            .flat_map(|c| (NFFT..length - NFFT).map(move |i| c * length + i))
            .map(|i| (signal[i] - back[i]).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-4, "{worst}");
    }

    #[test]
    fn overlap_add_with_one_chunk_is_identity() {
        let mut acc = OverlapAdd::new(1, 8);
        let block = [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        let weight = [0.5f32; 8];
        acc.add(0, &block, 8, 2, 6, &weight);
        let mut out = Vec::new();
        assert_eq!(acc.flush(6, &mut out), 6);
        assert_eq!(out, [3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
    }

    #[test]
    fn the_cross_fade_is_demucs_triangle() {
        let w = transition_weight(6);
        assert_eq!(w, [1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0, 2.0 / 3.0, 1.0 / 3.0]);
    }
}
