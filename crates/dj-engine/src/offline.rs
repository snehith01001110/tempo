//! Offline rendering: the live code path, driven as fast as possible into memory or a WAV.

use std::path::Path;

use dj_core::config::EngineConfig;
use dj_core::timeline::Timeline;

use crate::EngineError;
use crate::engine::Engine;
use crate::media::MediaLibrary;

/// Rendered stereo audio.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    /// Sample rate.
    pub sample_rate_hz: u32,
    /// Left channel.
    pub left: Vec<f32>,
    /// Right channel.
    pub right: Vec<f32>,
}

/// A timeline to switch to while rendering (installed at the first block at or after
/// `Timeline::start_sample`).
pub struct Swap {
    /// The new timeline.
    pub timeline: Timeline,
}

/// Renders `frames` output frames of `timeline` (and any later `swaps`). The limiter's
/// look-ahead delay is compensated, so output sample `i` is timeline sample `i`.
pub fn render(
    cfg: &EngineConfig,
    media: &MediaLibrary,
    timeline: Timeline,
    swaps: Vec<Swap>,
    frames: usize,
) -> Result<Rendered, EngineError> {
    let mut engine = Engine::new(cfg);
    engine.install(timeline, media)?;
    let block = engine.block_frames();
    let latency = engine.latency();
    let total = frames + latency;
    let mut left = Vec::with_capacity(total + block);
    let mut right = Vec::with_capacity(total + block);
    let mut bl = vec![0.0f32; block];
    let mut br = vec![0.0f32; block];
    let mut pending = swaps.into_iter().peekable();
    let mut retired = Vec::new();
    while left.len() < total {
        while let Some(swap) = pending.next_if(|s| s.timeline.start_sample <= engine.position()) {
            if let Some(old) = engine.install(swap.timeline, media)? {
                retired.push(old);
            }
        }
        engine.render_block(&mut bl, &mut br);
        left.extend_from_slice(&bl);
        right.extend_from_slice(&br);
    }
    drop(retired);
    left.drain(..latency);
    right.drain(..latency);
    left.truncate(frames);
    right.truncate(frames);
    Ok(Rendered {
        sample_rate_hz: cfg.sample_rate_hz,
        left,
        right,
    })
}

/// Output frames needed to play `timeline` to its end, plus `tail_s` for effect tails.
pub fn timeline_length(timeline: &Timeline, tail_s: f64) -> usize {
    let end = timeline
        .clips
        .iter()
        .filter_map(|c| c.warp.span().map(|(_, e)| e))
        .max()
        .unwrap_or(0);
    end as usize + (tail_s * f64::from(timeline.sample_rate_hz)) as usize
}

/// Writes 32-bit float stereo WAV.
pub fn write_wav(path: &Path, audio: &Rendered) -> Result<(), EngineError> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: audio.sample_rate_hz,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let err = |e: hound::Error| EngineError::Output(format!("{}: {e}", path.display()));
    let mut writer = hound::WavWriter::create(path, spec).map_err(err)?;
    for (l, r) in audio.left.iter().zip(&audio.right) {
        writer.write_sample(*l).map_err(err)?;
        writer.write_sample(*r).map_err(err)?;
    }
    writer.finalize().map_err(err)
}
