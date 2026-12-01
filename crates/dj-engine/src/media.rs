//! Tracks loaded into memory at the engine rate.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use dj_core::decode::{DecodedAudio, Decoder};
use dj_core::ids::TrackId;
use dj_core::stems::{Stem, StemAudio};
use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Resampler};

use crate::EngineError;

/// A whole track as stereo `f32` at the engine rate. Decoded and resampled before it may play:
/// the engine never streams from disk.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackBuffer {
    /// Left channel.
    pub left: Vec<f32>,
    /// Right channel.
    pub right: Vec<f32>,
}

impl TrackBuffer {
    /// Number of frames.
    pub fn frames(&self) -> usize {
        self.left.len()
    }

    /// Converts decoded audio (any rate, mono or stereo) to the engine rate.
    pub fn from_decoded(audio: &DecodedAudio, engine_rate: u32) -> Result<Self, EngineError> {
        let left = audio.channels.first().cloned().unwrap_or_default();
        let right = audio
            .channels
            .get(1)
            .cloned()
            .unwrap_or_else(|| left.clone());
        if audio.sample_rate_hz == engine_rate || left.is_empty() {
            return Ok(Self { left, right });
        }
        let frames = left.len();
        let input = vec![left, right];
        let mut resampler = Fft::<f32>::new(
            audio.sample_rate_hz as usize,
            engine_rate as usize,
            1024,
            2,
            FixedSync::Both,
        )
        .map_err(|e| EngineError::Load(format!("resampler: {e}")))?;
        let adapter = SequentialSliceOfVecs::new(&input, 2, frames)
            .map_err(|e| EngineError::Load(format!("resampler input: {e}")))?;
        let out = resampler
            .process_all(&adapter, frames, None)
            .map_err(|e| EngineError::Load(format!("resampling: {e}")))?;
        let expected = (frames as f64 * f64::from(engine_rate) / f64::from(audio.sample_rate_hz))
            .round() as usize;
        let data = out.take_data();
        let produced = data.len() / 2;
        let n = expected.min(produced);
        let mut l = Vec::with_capacity(n);
        let mut r = Vec::with_capacity(n);
        for frame in data.chunks_exact(2).take(n) {
            l.push(frame[0]);
            r.push(frame[1]);
        }
        Ok(Self { left: l, right: r })
    }

    /// Decodes a file and converts it to the engine rate.
    pub fn load(decoder: &dyn Decoder, path: &Path, engine_rate: u32) -> Result<Self, EngineError> {
        let audio = decoder
            .decode(path)
            .map_err(|e| EngineError::Load(format!("{}: {e}", path.display())))?;
        Self::from_decoded(&audio, engine_rate)
    }

    /// Frame `i` with cubic (Hermite) interpolation at fractional position `pos`; silence
    /// outside the track.
    #[inline]
    pub(crate) fn sample(&self, pos: f64) -> (f32, f32) {
        let i = pos.floor();
        let frac = (pos - i) as f32;
        let i = i as i64;
        let at = |ch: &[f32], k: i64| -> f32 {
            if k < 0 || k as usize >= ch.len() {
                0.0
            } else {
                ch[k as usize]
            }
        };
        if frac == 0.0 {
            return (at(&self.left, i), at(&self.right, i));
        }
        let interp = |ch: &[f32]| {
            let (y0, y1, y2, y3) = (at(ch, i - 1), at(ch, i), at(ch, i + 1), at(ch, i + 2));
            let c1 = 0.5 * (y2 - y0);
            let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
            let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
            ((c3 * frac + c2) * frac + c1) * frac + y1
        };
        (interp(&self.left), interp(&self.right))
    }
}

/// A track's separated stems at the engine rate, in [`Stem::ALL`] order (`None` where the
/// separator gave no such stem). Summed they reproduce the track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StemBuffers {
    /// Drums, bass, vocals, other.
    pub stems: [Option<TrackBuffer>; 4],
}

impl StemBuffers {
    /// Converts separated stems (any rate) to the engine rate.
    pub fn from_audio(audio: &StemAudio, engine_rate: u32) -> Result<Self, EngineError> {
        let mut out = Self::default();
        for (i, stem) in Stem::ALL.iter().enumerate() {
            if let Some(channels) = audio.get(*stem) {
                let decoded = DecodedAudio {
                    sample_rate_hz: audio.sample_rate_hz,
                    channels: channels.to_vec(),
                    gapless_trimmed: true,
                    codec: "stems".into(),
                };
                out.stems[i] = Some(TrackBuffer::from_decoded(&decoded, engine_rate)?);
            }
        }
        Ok(out)
    }
}

/// Loaded tracks by identity, with their stems when available.
#[derive(Clone, Debug, Default)]
pub struct MediaLibrary {
    tracks: HashMap<TrackId, Arc<TrackBuffer>>,
    stems: HashMap<TrackId, Arc<StemBuffers>>,
}

impl MediaLibrary {
    /// An empty library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a loaded track.
    pub fn insert(&mut self, id: TrackId, track: TrackBuffer) {
        self.tracks.insert(id, Arc::new(track));
    }

    /// A loaded track.
    pub fn get(&self, id: &TrackId) -> Option<Arc<TrackBuffer>> {
        self.tracks.get(id).cloned()
    }

    /// Adds a track's stems (the track itself must be inserted too).
    pub fn insert_stems(&mut self, id: TrackId, stems: StemBuffers) {
        self.stems.insert(id, Arc::new(stems));
    }

    /// A track's loaded stems.
    pub fn get_stems(&self, id: &TrackId) -> Option<Arc<StemBuffers>> {
        self.stems.get(id).cloned()
    }

    /// Whether a track is loaded.
    pub fn contains(&self, id: &TrackId) -> bool {
        self.tracks.contains_key(id)
    }

    /// Drops every track for which `keep` returns false.
    pub fn retain(&mut self, keep: impl Fn(&TrackId) -> bool) {
        self.tracks.retain(|id, _| keep(id));
        self.stems.retain(|id, _| keep(id));
    }

    /// Number of loaded tracks.
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether no track is loaded.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }
}
