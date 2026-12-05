//! Offline rendering: the live code path, driven as fast as possible into memory or a WAV.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use dj_core::config::EngineConfig;
use dj_core::ids::TrackId;
use dj_core::timeline::Timeline;

use crate::EngineError;
use crate::engine::Engine;
use crate::media::{MediaLibrary, StemBuffers, TrackBuffer, merge_spans, stem_windows};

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

/// Loads a track for [`render_windowed`]. Shared: a loader that already holds the track (a
/// live process measuring what it played) hands it over without a copy.
pub type TrackLoader<'a> = dyn FnMut(TrackId) -> Result<Arc<TrackBuffer>, EngineError> + 'a;
/// Loads a track's separated stems for a render (TX-06): the track, its loaded mix, and the
/// spans of it (engine-rate frames, sorted, merged) the render's clips need as stems
/// ([`stem_windows`]). `None` when the track has no stems: its clips then play as they do
/// live without stems (ADR 0047, ADR 0025).
pub type StemLoader<'a> = dyn FnMut(TrackId, &TrackBuffer, &[(u64, u64)]) -> Result<Option<StemBuffers>, EngineError>
    + 'a;
/// Receives rendered stereo frames from [`render_windowed`].
pub type FrameSink<'a> = dyn FnMut(&[f32], &[f32]) -> Result<(), EngineError> + 'a;

/// How far ahead of the playhead clips are installed (and their tracks loaded), in seconds.
const WINDOW_AHEAD_S: f64 = 30.0;
/// How long after its audio ends a clip stays installed, so effect tails finish, in seconds.
const WINDOW_BEHIND_S: f64 = 12.0;
/// How often the window moves, in seconds.
const WINDOW_STEP_S: f64 = 5.0;

/// Renders `frames` frames of a long `timeline` with bounded memory: only clips near the
/// playhead are installed (as successive timeline revisions, as live playback does), only their
/// tracks are loaded (through `load`), and output goes to `sink` block by block. The limiter's
/// look-ahead is compensated, as in [`render`].
pub fn render_windowed(
    cfg: &EngineConfig,
    timeline: &Timeline,
    frames: usize,
    load: &mut TrackLoader<'_>,
    sink: &mut FrameSink<'_>,
) -> Result<(), EngineError> {
    render_range(cfg, timeline, &RenderRange::whole(frames), load, sink)
}

/// What [`render_range`] renders.
#[derive(Clone, Debug)]
pub struct RenderRange {
    /// First output sample.
    pub from: u64,
    /// Number of frames.
    pub frames: usize,
    /// Run the master limiter (as live). Off, the output is the bare mix bus.
    pub limiter: bool,
    /// Only these clips (indices into the timeline's clips); `None` for all.
    pub clips: Option<Vec<usize>>,
    /// Play the master riser. It belongs to no song (ADR 0025): a song rendered alone leaves
    /// it out; the mix of a transition keeps it, as the room hears it.
    pub riser: bool,
}

impl RenderRange {
    /// The whole timeline from sample 0, as live.
    pub fn whole(frames: usize) -> Self {
        Self {
            from: 0,
            frames,
            limiter: true,
            clips: None,
            riser: true,
        }
    }
}

/// Like [`render_windowed`], over `range`: from any output sample, optionally only some
/// clips and without the limiter (an audit renders each track of a set alone this way).
pub fn render_range(
    cfg: &EngineConfig,
    timeline: &Timeline,
    range: &RenderRange,
    load: &mut TrackLoader<'_>,
    sink: &mut FrameSink<'_>,
) -> Result<(), EngineError> {
    render_range_metered(cfg, timeline, range, load, sink, &mut |_| {})
}

/// Like [`render_range`], handing `limiter_gain` the master limiter's smallest gain in each
/// block it renders (linear, 1 where it did nothing), in order (M10 EN-04: how long the
/// limiter holds the mix down).
pub fn render_range_metered(
    cfg: &EngineConfig,
    timeline: &Timeline,
    range: &RenderRange,
    load: &mut TrackLoader<'_>,
    sink: &mut FrameSink<'_>,
    limiter_gain: &mut dyn FnMut(f32),
) -> Result<(), EngineError> {
    render_range_inner(cfg, timeline, range, load, sink, limiter_gain, None, None)
}

/// Receives one deck's own signal from [`render_range_tapped`]: the deck, then its frames.
pub type DeckSink<'a> = dyn FnMut(u8, &[f32], &[f32]) -> Result<(), EngineError> + 'a;

/// Like [`render_range`], also handing `deck_sink` every deck's own post-fader signal (the
/// song it plays alone, with its automation and echo, before the decks are summed), frame
/// for frame with the mix, without the limiter's look-ahead delay: one pass gives the mix and
/// each song alone (TX-04). The mix is summed from the decks' signals
/// ([`Engine::render_block_tapped`]).
pub fn render_range_tapped(
    cfg: &EngineConfig,
    timeline: &Timeline,
    range: &RenderRange,
    load: &mut TrackLoader<'_>,
    sink: &mut FrameSink<'_>,
    deck_sink: &mut DeckSink<'_>,
) -> Result<(), EngineError> {
    render_range_inner(
        cfg,
        timeline,
        range,
        load,
        sink,
        &mut |_| {},
        Some(deck_sink),
        None,
    )
}

/// Like [`render_range_tapped`], with each track's stems from `stems` where its clips need
/// them (TX-06): what the live process plays with stems ready.
pub fn render_range_tapped_with_stems(
    cfg: &EngineConfig,
    timeline: &Timeline,
    range: &RenderRange,
    load: &mut TrackLoader<'_>,
    stems: &mut StemLoader<'_>,
    sink: &mut FrameSink<'_>,
    deck_sink: &mut DeckSink<'_>,
) -> Result<(), EngineError> {
    render_range_inner(
        cfg,
        timeline,
        range,
        load,
        sink,
        &mut |_| {},
        Some(deck_sink),
        Some(stems),
    )
}

/// Like [`render_range_metered`], with each track's stems from `stems` where its clips need
/// them (TX-06).
pub fn render_range_with_stems(
    cfg: &EngineConfig,
    timeline: &Timeline,
    range: &RenderRange,
    load: &mut TrackLoader<'_>,
    stems: &mut StemLoader<'_>,
    sink: &mut FrameSink<'_>,
    limiter_gain: &mut dyn FnMut(f32),
) -> Result<(), EngineError> {
    render_range_inner(
        cfg,
        timeline,
        range,
        load,
        sink,
        limiter_gain,
        None,
        Some(stems),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_range_inner(
    cfg: &EngineConfig,
    timeline: &Timeline,
    range: &RenderRange,
    load: &mut TrackLoader<'_>,
    sink: &mut FrameSink<'_>,
    limiter_gain: &mut dyn FnMut(f32),
    mut deck_sink: Option<&mut DeckSink<'_>>,
    mut stems: Option<&mut StemLoader<'_>>,
) -> Result<(), EngineError> {
    let sr = f64::from(cfg.sample_rate_hz);
    let ahead = (WINDOW_AHEAD_S * sr) as u64;
    let behind = (WINDOW_BEHIND_S * sr) as u64;
    let step = (WINDOW_STEP_S * sr) as u64;
    let frames = range.frames;
    let selected: Vec<_> = match &range.clips {
        Some(keep) => timeline
            .clips
            .iter()
            .enumerate()
            .filter(|(i, _)| keep.contains(i))
            .map(|(_, c)| c.clone())
            .collect(),
        None => timeline.clips.clone(),
    };
    let mut master = timeline.master.clone();
    if !range.riser {
        // The riser is no song's (ADR 0025): a song alone leaves it out.
        master.riser_level = None;
        master.riser_hz = None;
    }
    let timeline = &Timeline {
        clips: selected,
        master,
        ..timeline.clone()
    };
    let mut engine = Engine::new(cfg);
    engine.set_limiter(range.limiter);
    engine.seek(range.from);
    let block = engine.block_frames();
    let mut skip = engine.latency();
    let mut remaining = frames;
    let mut media = MediaLibrary::new();
    let mut revision = 0u64;
    let mut next_window = 0u64;
    let mut retired = Vec::new();
    let (mut bl, mut br) = (vec![0.0f32; block], vec![0.0f32; block]);
    let mut taps: Vec<(Vec<f32>, Vec<f32>)> = match deck_sink {
        Some(_) => (0..cfg.decks)
            .map(|_| (vec![0.0f32; block], vec![0.0f32; block]))
            .collect(),
        None => Vec::new(),
    };
    let mut tap_remaining = frames;
    while remaining > 0 {
        let now = engine.position();
        if now >= next_window {
            let clips: Vec<_> = timeline
                .clips
                .iter()
                .filter(|c| {
                    c.warp.span().is_some_and(|(start, end)| {
                        end.saturating_add(behind) >= now && start <= now + ahead
                    })
                })
                .cloned()
                .collect();
            let needed: BTreeSet<TrackId> = clips.iter().map(|c| c.media.track_id).collect();
            media.retain(|id| needed.contains(id));
            for id in &needed {
                if !media.contains(id) {
                    let track = load(*id)?;
                    if let Some(stems) = stems.as_deref_mut() {
                        // Every span any of the track's clips needs, over the whole range.
                        let frames = track.frames() as u64;
                        let mut spans: Vec<_> = timeline
                            .clips
                            .iter()
                            .filter(|c| c.media.track_id == *id)
                            .flat_map(|c| stem_windows(c, cfg.sample_rate_hz, frames))
                            .collect();
                        merge_spans(&mut spans);
                        if !spans.is_empty() {
                            let spans: Vec<(u64, u64)> =
                                spans.iter().map(|s| (s.start, s.end)).collect();
                            if let Some(b) = stems(*id, &track, &spans)? {
                                media.insert_stems(*id, b);
                            }
                        }
                    }
                    media.insert_shared(*id, track);
                }
            }
            revision += 1;
            let window = Timeline {
                revision,
                start_sample: now,
                clips,
                ..timeline.clone()
            };
            if let Some(old) = engine.install(window, &media)? {
                retired.push(old);
            }
            retired.clear();
            next_window = now + step;
        }
        match deck_sink.as_deref_mut() {
            Some(deck_sink) => {
                engine.render_block_tapped(&mut bl, &mut br, &mut taps);
                // The decks' signals are not delayed by the limiter: frame for frame with the
                // range from its first sample.
                let take = block.min(tap_remaining);
                if take > 0 {
                    for (k, (l, r)) in taps.iter().enumerate() {
                        deck_sink(k as u8, &l[..take], &r[..take])?;
                    }
                    tap_remaining -= take;
                }
            }
            None => engine.render_block(&mut bl, &mut br),
        }
        limiter_gain(engine.take_limiter_min_gain());
        let from = skip.min(block);
        skip -= from;
        let take = (block - from).min(remaining);
        if take > 0 {
            sink(&bl[from..from + take], &br[from..from + take])?;
            remaining -= take;
        }
    }
    Ok(())
}

/// Streams stereo `f32` frames into a 32-bit float WAV file.
pub struct WavSink {
    writer: hound::WavWriter<std::io::BufWriter<std::fs::File>>,
    path: std::path::PathBuf,
    peak: f32,
    frames: u64,
}

impl WavSink {
    /// Creates (or truncates) `path`.
    pub fn create(path: &Path, sample_rate_hz: u32) -> Result<Self, EngineError> {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: sample_rate_hz,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let writer = hound::WavWriter::create(path, spec)
            .map_err(|e| EngineError::Output(format!("{}: {e}", path.display())))?;
        Ok(Self {
            writer,
            path: path.to_owned(),
            peak: 0.0,
            frames: 0,
        })
    }

    /// Appends frames.
    pub fn write(&mut self, left: &[f32], right: &[f32]) -> Result<(), EngineError> {
        for (l, r) in left.iter().zip(right) {
            self.peak = self.peak.max(l.abs()).max(r.abs());
            self.writer.write_sample(*l).map_err(|e| self.err(&e))?;
            self.writer.write_sample(*r).map_err(|e| self.err(&e))?;
        }
        self.frames += left.len() as u64;
        Ok(())
    }

    /// Largest absolute sample written so far.
    pub fn peak(&self) -> f32 {
        self.peak
    }

    /// Frames written so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Finishes the file.
    pub fn finish(self) -> Result<(), EngineError> {
        let path = self.path.clone();
        self.writer
            .finalize()
            .map_err(|e| EngineError::Output(format!("{}: {e}", path.display())))
    }

    fn err(&self, e: &hound::Error) -> EngineError {
        EngineError::Output(format!("{}: {e}", self.path.display()))
    }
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
