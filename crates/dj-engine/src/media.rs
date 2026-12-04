//! Tracks loaded into memory at the engine rate.

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use dj_core::decode::{DecodeError, DecodedAudio, Decoder};
use dj_core::ids::TrackId;
use dj_core::stems::{Stem, StemAudio};
use dj_core::timeline::Clip;
use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Indexing, Resampler};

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

    /// Frames a track of `frames` frames at `rate` has once loaded at `engine_rate`.
    pub fn frames_at(frames: u64, rate: u32, engine_rate: u32) -> u64 {
        Converter::output_frames(frames, rate, engine_rate) as u64
    }

    /// Converts decoded audio (any rate, mono or stereo) to the engine rate.
    pub fn from_decoded(audio: &DecodedAudio, engine_rate: u32) -> Result<Self, EngineError> {
        let left = audio.channels.first().map_or(&[][..], Vec::as_slice);
        let right = audio.channels.get(1).map_or(left, Vec::as_slice);
        if audio.sample_rate_hz == engine_rate || left.is_empty() {
            return Ok(Self {
                left: left.to_vec(),
                right: right.to_vec(),
            });
        }
        let mut out = Self::with_capacity(Converter::output_frames(
            left.len() as u64,
            audio.sample_rate_hz,
            engine_rate,
        ));
        let mut conv = Converter::new(audio.sample_rate_hz, engine_rate, 0)?;
        conv.push(left, right, &mut |l, r| out.extend(l, r))?;
        let len = conv.finish(&mut |l, r| out.extend(l, r))?;
        out.truncate(len);
        Ok(out)
    }

    /// Decodes a file and converts it to the engine rate, piece by piece, straight into the
    /// final buffers (sized from the container's length when it records one): no copy of the
    /// whole file at its own rate is ever held. Sample for sample what
    /// [`TrackBuffer::from_decoded`] makes of the whole decode.
    pub fn load(decoder: &dyn Decoder, path: &Path, engine_rate: u32) -> Result<Self, EngineError> {
        let err = |e: &dyn std::fmt::Display| EngineError::Load(format!("{}: {e}", path.display()));
        let probe = decoder.probe(path).map_err(|e| err(&e))?;
        // A container's length can be a little short (an AAC file's priming): a margin, so
        // the buffers are not moved while they fill. Capacity never written is never resident.
        let mut out = Self::with_capacity(probe.frames.map_or(0, |f| {
            let n = Converter::output_frames(f, probe.sample_rate_hz, engine_rate);
            n + n / 100 + 16_384
        }));
        let mut conv: Option<Converter> = None;
        let mut failed: Option<EngineError> = None;
        let mut sink = |rate: u32, piece: &[&[f32]]| -> Result<(), DecodeError> {
            let (l, r) = stereo(piece);
            let c = match &mut conv {
                Some(c) => c,
                None => match Converter::new(rate, engine_rate, 0) {
                    Ok(c) => conv.insert(c),
                    Err(e) => {
                        failed = Some(e);
                        return Err(DecodeError::Unsupported("resampler".into()));
                    }
                },
            };
            if c.in_rate != rate {
                return Err(DecodeError::Corrupt(
                    "sample rate changed mid-stream".into(),
                ));
            }
            c.push(l, r, &mut |l, r| out.extend(l, r)).map_err(|e| {
                let why = e.to_string();
                failed = Some(e);
                DecodeError::Corrupt(why)
            })
        };
        let result = decoder.decode_pieces(path, &mut sink);
        if let Some(e) = failed {
            return Err(e);
        }
        result.map_err(|e| err(&e))?;
        let mut conv = conv.ok_or_else(|| err(&"no audio decoded"))?;
        let len = conv.finish(&mut |l, r| out.extend(l, r))?;
        out.truncate(len);
        Ok(out)
    }

    /// Frames `[start, end)` of the track at the engine rate, decoding only from near `start`
    /// (the decoder seeks where it can) to `end`: sample for sample the same span of
    /// [`TrackBuffer::load`]. Shorter when the track ends before `end`. For auditions, which
    /// need a transition's few seconds rather than two whole songs (TX-04).
    pub fn load_window(
        decoder: &dyn Decoder,
        path: &Path,
        engine_rate: u32,
        start: u64,
        end: u64,
    ) -> Result<Self, EngineError> {
        let err = |e: &dyn std::fmt::Display| EngineError::Load(format!("{}: {e}", path.display()));
        let end = end.max(start);
        let probe = decoder.probe(path).map_err(|e| err(&e))?;
        let in_rate = probe.sample_rate_hz;
        let mut out = Self::with_capacity((end - start) as usize);
        // The converter restarts one chunk before the chunk that makes `start`, at a chunk
        // boundary of the whole conversion: from there its output is the whole conversion's.
        let (in_from, mut conv) = if in_rate == engine_rate {
            let mut c = Converter::new(in_rate, engine_rate, 0)?;
            (c.made, c.taken) = (start, start);
            (start, c)
        } else {
            let probe_conv = Converter::new(in_rate, engine_rate, 0)?;
            let chunk = probe_conv.first_chunk_for(start);
            let first = chunk.saturating_sub(1);
            (
                first as u64 * probe_conv.in_chunk as u64,
                Converter::new(in_rate, engine_rate, first)?,
            )
        };
        let mut failed: Option<EngineError> = None;
        let mut reached = false;
        let mut sink = |rate: u32, piece: &[&[f32]]| -> Result<ControlFlow<()>, DecodeError> {
            if rate != in_rate {
                return Err(DecodeError::Corrupt(
                    "sample rate changed mid-stream".into(),
                ));
            }
            let (l, r) = stereo(piece);
            let mut keep = |at: u64, l: &[f32], r: &[f32]| {
                out.extend_window(at, l, r, start, end);
                reached |= at + l.len() as u64 >= end;
            };
            conv.push_at(l, r, &mut keep).map_err(|e| {
                let why = e.to_string();
                failed = Some(e);
                DecodeError::Corrupt(why)
            })?;
            Ok(if reached {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            })
        };
        let result = decoder.decode_pieces_from(path, in_from, &mut sink);
        if let Some(e) = failed {
            return Err(e);
        }
        result.map_err(|e| err(&e))?;
        if !reached {
            // The file ended inside the window: finish as the whole conversion does.
            let len = conv.finish_at(&mut |at, l, r| out.extend_window(at, l, r, start, end))?;
            out.truncate((len as u64).saturating_sub(start) as usize);
        }
        Ok(out)
    }

    fn with_capacity(frames: usize) -> Self {
        Self {
            left: Vec::with_capacity(frames),
            right: Vec::with_capacity(frames),
        }
    }

    /// Appends frames. When the buffers are full they are copied into larger ones rather than
    /// grown in place: on macOS a large allocation grown by `realloc` is moved by copy-on-write
    /// mapping, and its pages are then copied (or brought back from the compressor) the first
    /// time they are read, which would be on the render thread. A copy writes every page now.
    fn extend(&mut self, l: &[f32], r: &[f32]) {
        for (buf, add) in [(&mut self.left, l), (&mut self.right, r)] {
            if buf.len() + add.len() > buf.capacity() {
                let cap = (2 * buf.capacity()).max(buf.len() + add.len()).max(1 << 16);
                let mut bigger = Vec::with_capacity(cap);
                bigger.extend_from_slice(buf);
                *buf = bigger;
            }
            buf.extend_from_slice(add);
        }
    }

    /// Appends the part of frames `l`, `r` (the first at track frame `at`) inside
    /// `[start, end)`.
    fn extend_window(&mut self, at: u64, l: &[f32], r: &[f32], start: u64, end: u64) {
        let n = l.len() as u64;
        let a = start.clamp(at, at + n) - at;
        let b = end.clamp(at, at + n) - at;
        if b > a {
            self.extend(&l[a as usize..b as usize], &r[a as usize..b as usize]);
        }
    }

    fn truncate(&mut self, frames: usize) {
        self.left.truncate(frames);
        self.right.truncate(frames);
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

/// The left and right channels of a piece (a mono piece twice).
fn stereo<'a>(piece: &[&'a [f32]]) -> (&'a [f32], &'a [f32]) {
    let left = piece.first().copied().unwrap_or(&[]);
    (left, piece.get(1).copied().unwrap_or(left))
}

/// Frames of input per resampler chunk.
const CHUNK: usize = 1024;

/// Where the converter hands converted frames: the first frame's index in the output, then
/// the left and right channels.
type Emit<'a> = dyn FnMut(u64, &[f32], &[f32]) + 'a;

/// Converts a stream from one rate to another in pieces, giving sample for sample what
/// converting the whole stream at once gives: the same chunks through the same resampler, its
/// start-up delay dropped, and the last chunk, the padding and the length handled the same
/// way as [`rubato::Resampler::process_all`]. At equal rates it passes frames through.
struct Converter {
    in_rate: u32,
    out_rate: u32,
    resampler: Option<Fft<f32>>,
    in_chunk: usize,
    out_chunk: usize,
    /// Input not processed yet (a full chunk is processed only once more input follows it,
    /// so the last one is handled as the whole conversion handles it).
    pending: [Vec<f32>; 2],
    out: Vec<Vec<f32>>,
    /// Output frames still to drop: the resampler's delay.
    delay_left: usize,
    /// Input frames taken, counted from the start of the stream.
    taken: u64,
    /// Output frames made after the delay, counted from the start of the stream.
    made: u64,
    /// Output frames past this are not handed over (the whole conversion's length, once known).
    limit: u64,
}

impl Converter {
    /// A converter whose first input frame is the first of input chunk `first_chunk` (0: the
    /// start of the stream).
    fn new(in_rate: u32, out_rate: u32, first_chunk: usize) -> Result<Self, EngineError> {
        let mut c = Self {
            in_rate,
            out_rate,
            resampler: None,
            in_chunk: CHUNK,
            out_chunk: CHUNK,
            pending: [Vec::new(), Vec::new()],
            out: Vec::new(),
            delay_left: 0,
            taken: 0,
            made: 0,
            limit: u64::MAX,
        };
        if in_rate != out_rate {
            let r = Fft::<f32>::new(
                in_rate as usize,
                out_rate as usize,
                CHUNK,
                2,
                FixedSync::Both,
            )
            .map_err(|e| EngineError::Load(format!("resampler: {e}")))?;
            c.in_chunk = r.input_frames_next();
            c.out_chunk = r.output_frames_next();
            let delay = r.output_delay();
            let made_before = (first_chunk * c.out_chunk) as u64;
            c.delay_left = (delay as u64).saturating_sub(made_before) as usize;
            c.made = made_before.saturating_sub(delay as u64);
            c.taken = (first_chunk * c.in_chunk) as u64;
            c.out = vec![vec![0.0; r.output_frames_max()]; 2];
            c.pending = [
                Vec::with_capacity(2 * c.in_chunk),
                Vec::with_capacity(2 * c.in_chunk),
            ];
            c.resampler = Some(r);
        }
        Ok(c)
    }

    /// The length of the whole conversion of `frames` input frames.
    fn output_frames(frames: u64, in_rate: u32, out_rate: u32) -> usize {
        (frames as f64 * f64::from(out_rate) / f64::from(in_rate.max(1))).round() as usize
    }

    /// The input chunk whose output holds output frame `frame`.
    fn first_chunk_for(&self, frame: u64) -> usize {
        let delay = self.resampler.as_ref().map_or(0, |r| r.output_delay()) as u64;
        ((frame + delay) / self.out_chunk as u64) as usize
    }

    fn push(
        &mut self,
        l: &[f32],
        r: &[f32],
        emit: &mut dyn FnMut(&[f32], &[f32]),
    ) -> Result<(), EngineError> {
        self.push_at(l, r, &mut |_, l, r| emit(l, r))
    }

    /// Takes input frames; hands over output as it is made, with the output frame index of
    /// its first frame.
    fn push_at(&mut self, l: &[f32], r: &[f32], emit: &mut Emit<'_>) -> Result<(), EngineError> {
        if self.resampler.is_none() {
            emit(self.made, l, r);
            self.made += l.len() as u64;
            self.taken += l.len() as u64;
            return Ok(());
        }
        let mut at = 0;
        while at < l.len() {
            let room = 2 * self.in_chunk - self.pending[0].len();
            let take = room.min(l.len() - at);
            self.pending[0].extend_from_slice(&l[at..at + take]);
            self.pending[1].extend_from_slice(&r[at..at + take]);
            self.taken += take as u64;
            at += take;
            while self.pending[0].len() > self.in_chunk {
                self.process(None, emit)?;
            }
        }
        Ok(())
    }

    /// Runs one chunk: a full one from `pending` (`partial` `None`), or the last `n` frames
    /// padded with silence (`Some(n)`, `n` up to a chunk).
    fn process(&mut self, partial: Option<usize>, emit: &mut Emit<'_>) -> Result<(), EngineError> {
        let Some(resampler) = self.resampler.as_mut() else {
            return Ok(());
        };
        let fail = |e: &dyn std::fmt::Display| EngineError::Load(format!("resampling: {e}"));
        let frames = partial.unwrap_or(self.in_chunk).min(self.pending[0].len());
        let input = SequentialSliceOfVecs::new(&self.pending[..], 2, self.pending[0].len())
            .map_err(|e| fail(&e))?;
        let out_len = self.out[0].len();
        let mut output =
            SequentialSliceOfVecs::new_mut(&mut self.out[..], 2, out_len).map_err(|e| fail(&e))?;
        let indexing = Indexing {
            input_offset: 0,
            output_offset: 0,
            active_channels_mask: None,
            partial_len: partial.map(|_| frames),
        };
        let (_, made) = resampler
            .process_into_buffer(&input, &mut output, Some(&indexing))
            .map_err(|e| fail(&e))?;
        self.pending[0].drain(..frames);
        self.pending[1].drain(..frames);
        let drop = self.delay_left.min(made);
        self.delay_left -= drop;
        if made > drop {
            let keep = (made - drop).min(self.limit.saturating_sub(self.made) as usize);
            if keep > 0 {
                let to = drop + keep;
                emit(self.made, &self.out[0][drop..to], &self.out[1][drop..to]);
            }
            self.made += (made - drop) as u64;
        }
        Ok(())
    }

    /// Ends the stream; returns the whole conversion's length in frames. Hands over what is
    /// still to come (the caller cuts it to that length).
    fn finish(&mut self, emit: &mut dyn FnMut(&[f32], &[f32])) -> Result<usize, EngineError> {
        self.finish_at(&mut |_, l, r| emit(l, r))
    }

    /// As [`Converter::finish`], with output frame indices.
    fn finish_at(&mut self, emit: &mut Emit<'_>) -> Result<usize, EngineError> {
        let len = Self::output_frames(self.taken, self.in_rate, self.out_rate);
        if self.resampler.is_none() {
            return Ok(len);
        }
        self.limit = len as u64;
        if !self.pending[0].is_empty() {
            let n = self.pending[0].len();
            self.process(Some(n), emit)?;
        }
        let ratio = f64::from(self.out_rate) / f64::from(self.in_rate);
        let wanted = (ratio * self.taken as f64).ceil() as u64;
        while self.made < wanted || self.delay_left > 0 {
            let before = (self.made, self.delay_left);
            self.process(Some(0), emit)?;
            if (self.made, self.delay_left) == before {
                break;
            }
        }
        Ok(len)
    }
}

/// A track's separated stems at the engine rate over one span of the track: frames
/// `[start, start + frames)`, in [`Stem::ALL`] order (`None` where the separator gave no such
/// stem). Summed they reproduce the track's mix over that span (ADR 0017; `other` is derived as
/// the mix minus the stored stems, ST-03).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StemWindow {
    /// The track frame (engine rate) the window starts at.
    pub start: u64,
    /// Drums, bass, vocals, other, each `frames` long.
    pub stems: [Option<TrackBuffer>; 4],
}

impl StemWindow {
    /// Frames the window holds.
    pub fn frames(&self) -> u64 {
        self.stems
            .iter()
            .flatten()
            .map(|b| b.frames() as u64)
            .max()
            .unwrap_or(0)
    }

    /// Bytes its buffers take.
    pub fn bytes(&self) -> u64 {
        self.stems
            .iter()
            .flatten()
            .map(|t| (t.left.len() + t.right.len()) as u64 * 4)
            .sum()
    }
}

/// A track's separated stems at the engine rate, as windows over the spans of the track where
/// the timeline moves a stem away from unity (ST-05, ADR 0047). Outside every window a deck
/// plays the track's mix: the stems sum to it exactly, so the switch at a window's edge, where
/// every stem gain is 1, changes nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StemBuffers {
    /// The windows, in track order. Windows may overlap (they hold the same samples there);
    /// a deck reads the first that holds its position. Shared, so a set of windows can be
    /// kept while others are added or dropped without copying.
    pub windows: Vec<Arc<StemWindow>>,
}

/// Frames at each edge of a window that a deck still reads from the mix: the interpolator
/// reads one frame before a position and two after it.
const WINDOW_GUARD: f64 = 2.0;

impl StemBuffers {
    /// Converts whole separated stems (any rate) to the engine rate: one window over the whole
    /// track.
    pub fn from_audio(audio: &StemAudio, engine_rate: u32) -> Result<Self, EngineError> {
        let mut window = StemWindow::default();
        for (i, stem) in Stem::ALL.iter().enumerate() {
            if let Some(channels) = audio.get(*stem) {
                let decoded = DecodedAudio {
                    sample_rate_hz: audio.sample_rate_hz,
                    channels: channels.to_vec(),
                    gapless_trimmed: true,
                    codec: "stems".into(),
                };
                window.stems[i] = Some(TrackBuffer::from_decoded(&decoded, engine_rate)?);
            }
        }
        Ok(Self {
            windows: vec![Arc::new(window)],
        })
    }

    /// Stems over the given windows (put in track order).
    pub fn from_windows(windows: Vec<StemWindow>) -> Self {
        Self::from_shared(windows.into_iter().map(Arc::new).collect())
    }

    /// Stems over the given shared windows (put in track order).
    pub fn from_shared(mut windows: Vec<Arc<StemWindow>>) -> Self {
        windows.sort_by_key(|w| w.start);
        Self { windows }
    }

    /// Whether one window holds all of track frames `[start, end)`.
    pub fn covers(&self, start: u64, end: u64) -> bool {
        self.windows
            .iter()
            .any(|w| w.start <= start && end <= w.start + w.frames())
    }

    /// Bytes the windows take.
    pub fn bytes(&self) -> u64 {
        self.windows.iter().map(|w| w.bytes()).sum()
    }

    /// The window a deck reads at track position `pos` (engine-rate frames), if any.
    #[inline]
    pub(crate) fn window_at(&self, pos: f64) -> Option<&StemWindow> {
        self.windows.iter().map(|w| &**w).find(|w| {
            let start = w.start as f64;
            pos >= start + WINDOW_GUARD && pos + WINDOW_GUARD < start + w.frames() as f64
        })
    }
}

/// Margin on each side of a span where a stem moves, seconds of the track: a window holds it
/// so that the stem gains are back at 1 well before the deck returns to the mix (ST-05).
pub const STEM_WINDOW_MARGIN_S: f64 = 2.0;

/// A stem gain this close to 1 is unity.
const UNITY: f32 = 1e-6;

/// A span of a track a clip needs as stems: [`stem_windows`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StemSpan {
    /// First track frame (engine rate).
    pub start: u64,
    /// Track frame after the last.
    pub end: u64,
    /// The output sample from which a stem moves in it.
    pub needed_from: u64,
    /// The output sample after which the deck no longer reads it (the last move, plus the
    /// margin at the track's rate).
    pub needed_until: u64,
}

/// The spans of its track, in engine-rate frames, that `clip` needs as stems: where any of
/// its stem lanes is away from 1, mapped through its warp map (loops and jumps included) to
/// the track, with [`STEM_WINDOW_MARGIN_S`] each side, merged, within `[0, track_frames)`, in
/// order. Empty for a clip without stem lanes or whose lanes stay at 1. A clip that names its
/// stems and leaves some out (EN-02) needs them over all it plays.
pub fn stem_windows(clip: &Clip, sample_rate_hz: u32, track_frames: u64) -> Vec<StemSpan> {
    let Some((first, last)) = clip.warp.span() else {
        return Vec::new();
    };
    let away = |v: f32| (v - 1.0).abs() > UNITY;
    // Output spans where a lane is away from unity (a segment counts if either end is).
    let mut spans: Vec<(u64, u64)> = Vec::new();
    if clip.is_split() {
        spans.push((first, last));
    }
    let lanes = clip.lanes.stems.as_ref();
    for lane in lanes
        .into_iter()
        .flat_map(|l| [&l.drums, &l.bass, &l.vocals, &l.other])
        .flatten()
    {
        let (Some(p0), Some(pn)) = (lane.points.first(), lane.points.last()) else {
            continue;
        };
        if away(p0.value) {
            spans.push((first, p0.at));
        }
        for w in lane.points.windows(2) {
            if away(w[0].value) || away(w[1].value) {
                spans.push((w[0].at, w[1].at));
            }
        }
        if away(pn.value) {
            spans.push((pn.at, last));
        }
    }
    let margin = (STEM_WINDOW_MARGIN_S * f64::from(sample_rate_hz)).ceil();
    let mut windows: Vec<StemSpan> = spans
        .into_iter()
        .filter_map(|(a, b)| {
            let (a, b) = (a.clamp(first, last), b.clamp(first, last));
            if a > b {
                return None;
            }
            // The track positions played over [a, b]: its ends and every anchor inside.
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            let mut see = |x: f64| {
                lo = lo.min(x);
                hi = hi.max(x);
            };
            for t in [a, b] {
                if let Some(x) = clip.warp.source_at(t) {
                    see(x);
                }
            }
            for anchor in &clip.warp.anchors {
                if (a..=b).contains(&anchor.output_sample) {
                    see(anchor.source_frame);
                    see(anchor.leaves_from());
                }
            }
            if lo > hi {
                return None;
            }
            let start = (lo - margin).floor().max(0.0) as u64;
            let end = ((hi + margin).ceil().max(0.0) as u64).min(track_frames);
            (start < end).then_some(StemSpan {
                start,
                end,
                needed_from: a,
                needed_until: (b + margin as u64).min(last),
            })
        })
        .collect();
    merge_spans(&mut windows);
    windows
}

/// Sorts `spans` and merges those that overlap or touch (needed from the earliest, until the
/// latest).
pub fn merge_spans(spans: &mut Vec<StemSpan>) {
    spans.sort_unstable_by_key(|s| (s.start, s.end));
    let mut merged: Vec<StemSpan> = Vec::with_capacity(spans.len());
    for s in spans.drain(..) {
        match merged.last_mut() {
            Some(last) if s.start <= last.end => {
                last.end = last.end.max(s.end);
                last.needed_from = last.needed_from.min(s.needed_from);
                last.needed_until = last.needed_until.max(s.needed_until);
            }
            _ => merged.push(s),
        }
    }
    *spans = merged;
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

    /// Adds a loaded track that is shared with others.
    pub fn insert_shared(&mut self, id: TrackId, track: Arc<TrackBuffer>) {
        self.tracks.insert(id, track);
    }

    /// A loaded track.
    pub fn get(&self, id: &TrackId) -> Option<Arc<TrackBuffer>> {
        self.tracks.get(id).cloned()
    }

    /// Adds a track's stems (the track itself must be inserted too).
    pub fn insert_stems(&mut self, id: TrackId, stems: StemBuffers) {
        self.stems.insert(id, Arc::new(stems));
    }

    /// The tracks whose stems are loaded.
    pub fn with_stems(&self) -> Vec<TrackId> {
        self.stems.keys().copied().collect()
    }

    /// Drops a track's stems (the track stays).
    pub fn remove_stems(&mut self, id: &TrackId) {
        self.stems.remove(id);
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

    /// Bytes the loaded mixes and the loaded stems take: (mixes, stems).
    pub fn bytes(&self) -> (u64, u64) {
        let size = |t: &TrackBuffer| (t.left.len() + t.right.len()) as u64 * 4;
        let mixes = self.tracks.values().map(|t| size(t)).sum();
        let stems = self.stems.values().map(|s| s.bytes()).sum();
        (mixes, stems)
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::Path;

    use dj_core::analysis::TrackTags;
    use dj_core::decode::{DecodeError, DecodedAudio, Decoder, PieceSink, StreamInfo};
    use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
    use rubato::{Fft, FixedSync, Resampler};

    use super::TrackBuffer;

    /// The conversion as it was made before PF-04: the whole file through `process_all`.
    fn whole(audio: &DecodedAudio, engine_rate: u32) -> TrackBuffer {
        let left = audio.channels[0].clone();
        let right = audio
            .channels
            .get(1)
            .cloned()
            .unwrap_or_else(|| left.clone());
        if audio.sample_rate_hz == engine_rate {
            return TrackBuffer { left, right };
        }
        let frames = left.len();
        let input = vec![left, right];
        let mut r = Fft::<f32>::new(
            audio.sample_rate_hz as usize,
            engine_rate as usize,
            1024,
            2,
            FixedSync::Both,
        )
        .unwrap();
        let adapter = SequentialSliceOfVecs::new(&input, 2, frames).unwrap();
        let data = r.process_all(&adapter, frames, None).unwrap().take_data();
        let expected = (frames as f64 * f64::from(engine_rate) / f64::from(audio.sample_rate_hz))
            .round() as usize;
        let n = expected.min(data.len() / 2);
        let mut t = TrackBuffer {
            left: Vec::new(),
            right: Vec::new(),
        };
        for f in data.chunks_exact(2).take(n) {
            t.left.push(f[0]);
            t.right.push(f[1]);
        }
        t
    }

    /// A decoder of audio held in memory, handing it over in pieces of uneven sizes.
    struct Memory(DecodedAudio);

    impl Decoder for Memory {
        fn id(&self) -> &str {
            "memory"
        }
        fn handles_extension(&self, _: &str) -> bool {
            true
        }
        fn decode(&self, _: &Path) -> Result<DecodedAudio, DecodeError> {
            Ok(self.0.clone())
        }
        fn decode_pieces(
            &self,
            _: &Path,
            sink: &mut PieceSink<'_>,
        ) -> Result<StreamInfo, DecodeError> {
            let n = self.0.frames();
            let mut at = 0;
            let mut k = 0usize;
            while at < n {
                let len = [1152, 4096, 7, 1024, 2048, 1025][k % 6].min(n - at);
                let piece: Vec<&[f32]> = self.0.channels.iter().map(|c| &c[at..at + len]).collect();
                sink(self.0.sample_rate_hz, &piece)?;
                at += len;
                k += 1;
            }
            Ok(StreamInfo {
                sample_rate_hz: self.0.sample_rate_hz,
                channels: self.0.channels.len(),
                frames: n,
                gapless_trimmed: true,
                codec: "memory".into(),
            })
        }
        fn read_tags(&self, _: &Path) -> Result<TrackTags, DecodeError> {
            Ok(TrackTags::default())
        }
    }

    fn audio(rate: u32, frames: usize, channels: usize) -> DecodedAudio {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut noise = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        };
        DecodedAudio {
            sample_rate_hz: rate,
            channels: (0..channels)
                .map(|c| {
                    (0..frames)
                        .map(|i| (i as f32 * 0.01 * (c + 1) as f32).sin() * 0.5 + 0.1 * noise())
                        .collect()
                })
                .collect(),
            gapless_trimmed: true,
            codec: "memory".into(),
        }
    }

    #[test]
    fn loading_in_pieces_is_the_whole_conversion_sample_for_sample() {
        for (rate, frames, channels) in [
            (44_100, 200_000, 2),
            (44_100, 1_000, 2),
            (22_050, 50_001, 1),
            (48_000, 30_000, 2),
            (96_000, 77_777, 2),
            (44_100, 1_024 * 147, 2),
        ] {
            let a = audio(rate, frames, channels);
            let reference = whole(&a, 48_000);
            let loaded = TrackBuffer::load(&Memory(a.clone()), Path::new("x"), 48_000).unwrap();
            assert_eq!(loaded.frames(), reference.frames(), "{rate} {frames}");
            assert!(
                loaded == reference,
                "{rate} Hz, {frames} frames: samples differ"
            );
            assert!(TrackBuffer::from_decoded(&a, 48_000).unwrap() == reference);
        }
    }

    #[test]
    fn a_window_is_the_same_span_of_the_whole_load() {
        for rate in [44_100, 48_000, 32_000] {
            let a = audio(rate, 300_000, 2);
            let dec = Memory(a);
            let all = TrackBuffer::load(&dec, Path::new("x"), 48_000).unwrap();
            let n = all.frames() as u64;
            for (start, end) in [
                (0, 5_000),
                (1, 2),
                (12_345, 98_765),
                (100_000, 100_000 + 48_000),
                (n - 10_000, n),
                (n - 10_000, n + 50_000),
                (n + 5, n + 10),
            ] {
                let w = TrackBuffer::load_window(&dec, Path::new("x"), 48_000, start, end).unwrap();
                let (a, b) = (start.min(n) as usize, end.min(n) as usize);
                assert_eq!(w.frames(), b - a, "{rate} Hz [{start}, {end})");
                assert!(
                    w.left == all.left[a..b] && w.right == all.right[a..b],
                    "{rate} Hz [{start}, {end}): samples differ"
                );
            }
        }
    }
}
