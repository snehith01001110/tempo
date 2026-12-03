//! The decoder interface.
//!
//! Analysis and playback must decode a file identically: beat times are only valid against the
//! exact PCM they were measured on. Both therefore use the same [`Decoder`] implementation, and
//! its [`Decoder::id`] is part of the analysis provenance, so a decoder change re-analyzes.
//!
//! The trait lives here (no I/O happens in this crate) so the engine's loader threads and the
//! analysis worker can share an implementation without depending on each other.

use std::path::Path;

use crate::analysis::TrackTags;

/// Decoded audio: planar `f32` at the file's native sample rate.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedAudio {
    /// Native sample rate.
    pub sample_rate_hz: u32,
    /// One buffer per channel, all the same length.
    pub channels: Vec<Vec<f32>>,
    /// Whether encoder delay and padding were trimmed using gapless metadata. When `false`, the
    /// codec's priming delay is still in the audio; it is harmless because analysis and
    /// playback see the same PCM.
    pub gapless_trimmed: bool,
    /// Codec name, for reports.
    pub codec: String,
}

impl DecodedAudio {
    /// Number of frames.
    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    /// Duration in seconds.
    pub fn duration_s(&self) -> f64 {
        self.frames() as f64 / f64::from(self.sample_rate_hz.max(1))
    }

    /// Mono mixdown (mean of channels).
    pub fn to_mono(&self) -> Vec<f32> {
        let n = self.channels.len().max(1) as f32;
        let mut mono = vec![0.0; self.frames()];
        for channel in &self.channels {
            for (m, s) in mono.iter_mut().zip(channel) {
                *m += s / n;
            }
        }
        mono
    }
}

/// Why a file could not be decoded.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    /// The file could not be read.
    #[error("cannot read file: {0}")]
    Io(#[from] std::io::Error),
    /// The container or codec is not supported by this decoder.
    #[error("unsupported format: {0}")]
    Unsupported(String),
    /// The file is damaged or decodes inconsistently.
    #[error("corrupt or undecodable audio: {0}")]
    Corrupt(String),
    /// The file is protected by DRM (FairPlay, encrypted MP4). Such files are refused before
    /// any decoder reads their audio (ADR 0039).
    #[error("protected by DRM; cannot be played")]
    Protected,
}

/// Where [`Decoder::decode_pieces`] hands each piece: the sample rate and one slice per channel.
pub type PieceSink<'a> = dyn FnMut(u32, &[&[f32]]) -> Result<(), DecodeError> + 'a;

/// What [`Decoder::decode_pieces`] decoded: [`DecodedAudio`] without the samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    /// Native sample rate.
    pub sample_rate_hz: u32,
    /// Number of channels.
    pub channels: usize,
    /// Number of frames handed over.
    pub frames: usize,
    /// As [`DecodedAudio::gapless_trimmed`].
    pub gapless_trimmed: bool,
    /// Codec name, for reports.
    pub codec: String,
}

/// Turns audio files into PCM and reads their tags.
pub trait Decoder: Send + Sync {
    /// Identity and version, e.g. `symphonia-0.6.1`. Part of the analysis provenance.
    fn id(&self) -> &str;

    /// Whether this decoder handles files with this extension (lowercase, without the dot).
    fn handles_extension(&self, extension: &str) -> bool;

    /// Decodes the whole file into memory.
    fn decode(&self, path: &Path) -> Result<DecodedAudio, DecodeError>;

    /// Decodes the file in pieces, in order, handing each to `sink` (planar: one slice per
    /// channel, all the same length) and holding none of them: what [`Decoder::decode`] would
    /// return, without the whole file in memory at once. The pieces joined are exactly the
    /// channels `decode` returns, and it fails where `decode` fails. Returns the stream's
    /// description.
    ///
    /// The default decodes the whole file and hands it over as one piece; a decoder that can
    /// stream overrides it (analysis of a long track then needs a fraction of the memory).
    fn decode_pieces(
        &self,
        path: &Path,
        sink: &mut PieceSink<'_>,
    ) -> Result<StreamInfo, DecodeError> {
        let audio = self.decode(path)?;
        let channels: Vec<&[f32]> = audio.channels.iter().map(Vec::as_slice).collect();
        sink(audio.sample_rate_hz, &channels)?;
        Ok(StreamInfo {
            sample_rate_hz: audio.sample_rate_hz,
            channels: audio.channels.len(),
            frames: audio.frames(),
            gapless_trimmed: audio.gapless_trimmed,
            codec: audio.codec,
        })
    }

    /// Reads title, artist, album and the BPM and key hints from the file's tags.
    fn read_tags(&self, path: &Path) -> Result<TrackTags, DecodeError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_mixdown_and_duration() {
        let audio = DecodedAudio {
            sample_rate_hz: 4,
            channels: vec![vec![1.0, 0.0, 0.5, -1.0], vec![0.0, 0.0, 0.5, 1.0]],
            gapless_trimmed: true,
            codec: "pcm".to_owned(),
        };
        assert_eq!(audio.frames(), 4);
        assert_eq!(audio.duration_s(), 1.0);
        assert_eq!(audio.to_mono(), vec![0.5, 0.0, 0.5, 0.0]);
    }
}
