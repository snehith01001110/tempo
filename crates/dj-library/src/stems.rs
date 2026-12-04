//! Separated stems on disk (ADR 0017, 0024; M10 ST-03).
//!
//! Three stems are stored, vocals, drums and bass, as 16-bit FLAC at the file's own sample
//! rate. The fourth, `other`, is never stored: [`StemStore::load`] derives it as the decoded
//! file minus the three, so the four sum to the file sample for sample whatever the separator
//! did and however the three were rounded.
//!
//! Layout: `<root>/v2/<separator>/<track hash>/`, holding `vocals.flac`, `drums.flac`,
//! `bass.flac`, `entry.json` (shape and per-stem scale; written last, so an entry without it
//! is incomplete and ignored) and `used` (when it was last saved or loaded, in Unix
//! milliseconds; [`FsStemStore::enforce_cap`] deletes the least recently used first). Each file
//! is written under a temporary name and renamed. Stems stored by an earlier format (`*.stem`
//! under `<root>/<separator>/`) are not read: they are made again, not migrated.

use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use dj_core::ids::{Digest, TrackId};
use dj_core::stems::{Stem, StemAudio, StemStore, StemStoreError};
use flacenc::component::BitRepr;
use flacenc::error::Verify;
use serde::{Deserialize, Serialize};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, ReadOnlySource};
use symphonia::core::meta::MetadataOptions;

/// Format of an entry. Bump it when the layout or the encoding changes; entries of another
/// format are made again.
pub const STEM_FORMAT: u32 = 2;

/// The stems that are stored; `other` is derived on load.
pub const STORED_STEMS: [Stem; 3] = [Stem::Vocals, Stem::Drums, Stem::Bass];

/// Full scale of the 16-bit encoding.
const FULL_SCALE: f32 = 32_768.0;

/// FLAC block size (the encoder's default).
const BLOCK_SIZE: usize = 4096;

/// A [`StemStore`] in a directory.
#[derive(Clone, Debug)]
pub struct FsStemStore {
    root: PathBuf,
}

/// The shape of a stored entry (`entry.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct EntryMeta {
    format: u32,
    separator: String,
    sample_rate_hz: u32,
    channels: u32,
    frames: u64,
    /// Per stored stem: the factor the 16-bit values are scaled by (1, or the stem's peak when
    /// it exceeds full scale, so nothing clips).
    scales: Vec<(Stem, f32)>,
}

/// A stored entry's files, as [`FsStemStore::stored`] gives them.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredStems {
    /// The file's own sample rate, which the stems are stored at.
    pub sample_rate_hz: u32,
    /// Channels.
    pub channels: u32,
    /// The true length in frames (the files are padded to whole FLAC blocks past it).
    pub frames: u64,
    /// Each stored stem ([`STORED_STEMS`]): its FLAC file and the factor its decoded values are
    /// multiplied by.
    pub files: Vec<(Stem, PathBuf, f32)>,
}

/// One stored entry, as [`FsStemStore::entries`] lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StemEntry {
    /// The track (its content hash).
    pub track: TrackId,
    /// Directory name of the separator (its id, made safe for a file name).
    pub separator_dir: String,
    /// Bytes on disk.
    pub bytes: u64,
    /// When it was last saved or loaded, Unix milliseconds (0 if unknown).
    pub used_unix_ms: u64,
}

/// What [`FsStemStore::enforce_cap`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Eviction {
    /// Bytes stored before.
    pub bytes_before: u64,
    /// Bytes stored after.
    pub bytes_after: u64,
    /// Entries deleted, in the order they were deleted.
    pub removed: Vec<StemEntry>,
}

impl FsStemStore {
    /// A store rooted at `root` (created on first save).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn format_dir(&self) -> PathBuf {
        self.root.join(format!("v{STEM_FORMAT}"))
    }

    fn dir(&self, track: TrackId, separator: &str) -> PathBuf {
        self.format_dir()
            .join(safe_name(separator))
            .join(track.to_string())
    }

    /// Whether a complete entry of the current format holds `track`'s stems by `separator`.
    pub fn contains(&self, track: TrackId, separator: &str) -> bool {
        let meta = self.dir(track, separator).join("entry.json");
        std::fs::read_to_string(meta)
            .ok()
            .and_then(|t| serde_json::from_str::<EntryMeta>(&t).ok())
            .is_some_and(|m| m.format == STEM_FORMAT)
    }

    /// Where `track`'s stored stems by `separator` are, for reading spans of them without
    /// loading them whole (ST-05), or `None` if there is no entry of the current format. Marks
    /// the entry used, as [`StemStore::load`] does.
    pub fn stored(
        &self,
        track: TrackId,
        separator: &str,
    ) -> Result<Option<StoredStems>, StemStoreError> {
        let dir = self.dir(track, separator);
        let meta_path = dir.join("entry.json");
        let Ok(text) = std::fs::read_to_string(&meta_path) else {
            return Ok(None);
        };
        let meta: EntryMeta = serde_json::from_str(&text).map_err(|e| corrupt(&meta_path, e))?;
        if meta.format != STEM_FORMAT {
            return Ok(None);
        }
        let mut files = Vec::with_capacity(STORED_STEMS.len());
        for stem in STORED_STEMS {
            let scale = meta
                .scales
                .iter()
                .find(|(s, _)| *s == stem)
                .map(|(_, k)| *k)
                .ok_or_else(|| corrupt(&meta_path, format!("no scale for {}", stem.name())))?;
            files.push((stem, dir.join(format!("{}.flac", stem.name())), scale));
        }
        self.mark_used_at(track, separator, now_unix_ms())?;
        Ok(Some(StoredStems {
            sample_rate_hz: meta.sample_rate_hz,
            channels: meta.channels,
            frames: meta.frames,
            files,
        }))
    }

    /// Records that `track`'s stems by `separator` were used at `unix_ms`.
    pub fn mark_used_at(
        &self,
        track: TrackId,
        separator: &str,
        unix_ms: u64,
    ) -> Result<(), StemStoreError> {
        let dir = self.dir(track, separator);
        if !dir.join("entry.json").is_file() {
            return Ok(());
        }
        write_atomic(&dir.join("used"), unix_ms.to_string().as_bytes())
    }

    /// Every complete entry of the current format, in no particular order.
    pub fn entries(&self) -> Result<Vec<StemEntry>, StemStoreError> {
        let mut out = Vec::new();
        let base = self.format_dir();
        for sep in read_dirs(&base)? {
            let separator_dir = file_name(&sep);
            for dir in read_dirs(&sep)? {
                if !dir.join("entry.json").is_file() {
                    continue;
                }
                let Ok(digest) = file_name(&dir).parse::<Digest>() else {
                    continue;
                };
                // The stems and their description; the `used` marker is not counted.
                let mut bytes = 0;
                for f in std::fs::read_dir(&dir).map_err(|e| io(&dir, e))? {
                    let f = f.map_err(|e| io(&dir, e))?;
                    if f.file_name() != "used" {
                        bytes += f.metadata().map_err(|e| io(&f.path(), e))?.len();
                    }
                }
                let used_unix_ms = std::fs::read_to_string(dir.join("used"))
                    .ok()
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0);
                out.push(StemEntry {
                    track: TrackId(digest),
                    separator_dir: separator_dir.clone(),
                    bytes,
                    used_unix_ms,
                });
            }
        }
        Ok(out)
    }

    /// Bytes of every stored entry (what the status reports).
    pub fn size_bytes(&self) -> Result<u64, StemStoreError> {
        Ok(self.entries()?.iter().map(|e| e.bytes).sum())
    }

    /// Deletes the entries used longest ago until the store holds at most `cap_bytes`. Entries
    /// of tracks in `keep` (the current plan) are never deleted, even if the store stays over
    /// the cap. Ties are broken by path, so the order is deterministic.
    pub fn enforce_cap(
        &self,
        cap_bytes: u64,
        keep: &HashSet<TrackId>,
    ) -> Result<Eviction, StemStoreError> {
        let mut entries = self.entries()?;
        let bytes_before: u64 = entries.iter().map(|e| e.bytes).sum();
        entries.sort_by(|a, b| {
            (a.used_unix_ms, &a.separator_dir, a.track.to_string()).cmp(&(
                b.used_unix_ms,
                &b.separator_dir,
                b.track.to_string(),
            ))
        });
        let mut total = bytes_before;
        let mut removed = Vec::new();
        for entry in entries {
            if total <= cap_bytes {
                break;
            }
            if keep.contains(&entry.track) {
                continue;
            }
            let dir = self
                .format_dir()
                .join(&entry.separator_dir)
                .join(entry.track.to_string());
            // The commit marker goes first: a crash halfway leaves an ignored entry.
            let _ = std::fs::remove_file(dir.join("entry.json"));
            std::fs::remove_dir_all(&dir).map_err(|e| io(&dir, e))?;
            total = total.saturating_sub(entry.bytes);
            removed.push(entry);
        }
        Ok(Eviction {
            bytes_before,
            bytes_after: total,
            removed,
        })
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn safe_name(separator: &str) -> String {
    separator
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn read_dirs(dir: &Path) -> Result<Vec<PathBuf>, StemStoreError> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| io(dir, e))? {
        let path = e.map_err(|e| io(dir, e))?.path();
        if path.is_dir() {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

fn io(path: &Path, e: impl std::fmt::Display) -> StemStoreError {
    StemStoreError::Io(format!("{}: {e}", path.display()))
}

fn corrupt(path: &Path, why: impl std::fmt::Display) -> StemStoreError {
    StemStoreError::Corrupt(format!("{}: {why}", path.display()))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StemStoreError> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes).map_err(|e| io(&tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| io(path, e))
}

/// The factor a stem is stored at: 1, or its peak if that exceeds full scale.
fn scale_for(channels: &[Vec<f32>]) -> f32 {
    let peak =
        channels.iter().flatten().fold(
            0.0f32,
            |m, v| if v.is_finite() { m.max(v.abs()) } else { m },
        );
    peak.max(1.0)
}

/// 16-bit value of `v` at `scale` (rounded to nearest, clamped).
fn quantize(v: f32, scale: f32) -> i32 {
    let v = if v.is_finite() { v } else { 0.0 };
    ((v / scale) * FULL_SCALE)
        .round()
        .clamp(-FULL_SCALE, FULL_SCALE - 1.0) as i32
}

/// A 16-bit FLAC stream encoded block by block as samples arrive: only the compressed bytes
/// are held, never the track (flacenc's own frame structures are larger than the samples, so
/// each frame is written out as soon as it is made). Whole blocks only: flacenc records a short last block as the
/// stream's minimum block size, which symphonia's reader then fails to sync on, so the end is
/// padded with silence (`entry.json` holds the true length).
struct FlacStream {
    config: flacenc::error::Verified<flacenc::config::Encoder>,
    stream: flacenc::component::Stream,
    fill: (flacenc::source::FrameBuf, flacenc::source::Context),
    channels: usize,
    /// Interleaved samples of the block being filled.
    pending: Vec<i32>,
    /// The encoded frames.
    bytes: flacenc::bitsink::ByteSink,
    blocks: usize,
    frames: usize,
}

impl FlacStream {
    fn new(path: &Path, channels: usize, rate: u32) -> Result<Self, StemStoreError> {
        let fail = |e: &dyn std::fmt::Debug| io(path, format!("FLAC encoder: {e:?}"));
        let config = flacenc::config::Encoder::default()
            .into_verified()
            .map_err(|(_, e)| fail(&e))?;
        let mut stream =
            flacenc::component::Stream::new(rate as usize, channels, 16).map_err(|e| fail(&e))?;
        stream
            .stream_info_mut()
            .set_block_sizes(BLOCK_SIZE, BLOCK_SIZE)
            .map_err(|e| fail(&e))?;
        Ok(Self {
            config,
            stream,
            fill: (
                flacenc::source::FrameBuf::with_size(channels, BLOCK_SIZE).map_err(|e| fail(&e))?,
                flacenc::source::Context::new(16, channels),
            ),
            channels,
            pending: Vec::with_capacity(BLOCK_SIZE * channels),
            bytes: flacenc::bitsink::ByteSink::new(),
            blocks: 0,
            frames: 0,
        })
    }

    /// Appends equal-length channels, quantized at `scale`.
    fn push(&mut self, path: &Path, channels: &[&[f32]], scale: f32) -> Result<(), StemStoreError> {
        let n = channels.first().map_or(0, |c| c.len());
        if channels.len() != self.channels || channels.iter().any(|c| c.len() != n) {
            return Err(io(path, "ragged or miscounted channels"));
        }
        for i in 0..n {
            for ch in channels {
                self.pending.push(quantize(ch[i], scale));
            }
            if self.pending.len() == BLOCK_SIZE * self.channels {
                self.encode_block(path)?;
            }
        }
        self.frames += n;
        Ok(())
    }

    fn encode_block(&mut self, path: &Path) -> Result<(), StemStoreError> {
        use flacenc::source::Fill;
        let fail = |e: &dyn std::fmt::Debug| io(path, format!("FLAC encoding: {e:?}"));
        self.fill
            .fill_interleaved(&self.pending)
            .map_err(|e| fail(&e))?;
        let number = self
            .fill
            .1
            .current_frame_number()
            .ok_or_else(|| fail(&"no frame number"))?;
        let frame = flacenc::encode_fixed_size_frame(
            &self.config,
            &self.fill.0,
            number,
            self.stream.stream_info(),
        )
        .map_err(|e| fail(&e))?;
        self.stream.stream_info_mut().update_frame_info(&frame);
        frame
            .write(&mut self.bytes)
            .map_err(|e| fail(&format!("{e:?}")))?;
        self.pending.clear();
        self.blocks += 1;
        Ok(())
    }

    /// Pads the last block and returns the file's bytes.
    fn finish(mut self, path: &Path) -> Result<Vec<u8>, StemStoreError> {
        if !self.pending.is_empty() || self.blocks == 0 {
            self.pending.resize(BLOCK_SIZE * self.channels, 0);
            self.encode_block(path)?;
        }
        let md5 = self.fill.1.md5_digest();
        let info = self.stream.stream_info_mut();
        info.set_md5_digest(&md5);
        info.set_total_samples(self.blocks * BLOCK_SIZE);
        // The stream holds no frames: this writes the signature and the stream information,
        // which the frames' bytes follow.
        let mut sink = flacenc::bitsink::ByteSink::new();
        self.stream
            .write(&mut sink)
            .map_err(|e| io(path, format!("FLAC encoding: {e:?}")))?;
        let mut out = sink.into_inner();
        out.extend_from_slice(&self.bytes.into_inner());
        Ok(out)
    }
}

fn encode_flac(
    path: &Path,
    channels: &[Vec<f32>],
    scale: f32,
    rate: u32,
) -> Result<Vec<u8>, StemStoreError> {
    let mut stream = FlacStream::new(path, channels.len(), rate)?;
    let frames = channels.first().map_or(0, Vec::len);
    let mut at = 0;
    while at < frames {
        let end = (at + BLOCK_SIZE).min(frames);
        let piece: Vec<&[f32]> = channels.iter().map(|c| &c[at..end]).collect();
        stream.push(path, &piece, scale)?;
        at = end;
    }
    stream.finish(path)
}

/// Decodes a FLAC file this store wrote: planar channels of 16-bit values as `f32`
/// (`value / 32768`, exact).
fn decode_flac(path: &Path, bytes: Vec<u8>) -> Result<(u32, Vec<Vec<f32>>), StemStoreError> {
    // Read as a plain stream: these files carry no trailing tags, and symphonia's search for
    // them fails on short in-memory sources.
    let source = ReadOnlySource::new(Cursor::new(bytes));
    let mss = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("flac");
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| corrupt(path, format!("probe: {e}")))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| corrupt(path, "no audio track"))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| corrupt(path, "no audio parameters"))?
        .clone();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| corrupt(path, e))?;
    let mut rate = params.sample_rate.unwrap_or(0);
    let mut channels: Vec<Vec<f32>> = Vec::new();
    let mut scratch: Vec<Vec<f32>> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(corrupt(path, format!("packet: {e}"))),
        };
        if packet.track_id != track_id {
            continue;
        }
        let buf = decoder
            .decode(&packet)
            .map_err(|e| corrupt(path, format!("decode: {e}")))?;
        rate = buf.spec().rate();
        buf.copy_to_vecs_planar::<f32>(&mut scratch);
        if channels.is_empty() {
            channels = vec![Vec::new(); scratch.len()];
        }
        if scratch.len() != channels.len() {
            return Err(corrupt(path, "channel count changed"));
        }
        for (dst, src) in channels.iter_mut().zip(&scratch) {
            dst.extend_from_slice(src);
        }
    }
    Ok((rate, channels))
}

/// What a [`StemWriter`] quantizes at: 16-bit values scaled to twice full scale, since a
/// streamed stem's peak is not known when its first block is written. A stem louder than that
/// (6 dB over full scale) is clamped; `other`, derived on load, still makes the four sum to the
/// file exactly.
pub const STREAM_SCALE: f32 = 2.0;

/// An entry written as a separator finalises its output, piece by piece (ST-02: memory stays
/// flat whatever the track's length). Created by [`FsStemStore::writer`]; the entry exists once
/// [`StemWriter::finish`] has written `entry.json`.
pub struct StemWriter {
    dir: PathBuf,
    separator: String,
    rate: u32,
    channels: usize,
    streams: Vec<(Stem, FlacStream)>,
}

impl FsStemStore {
    /// Starts writing `track`'s stored stems by `separator`, at the file's rate and channel
    /// count. Any existing entry is invalidated first.
    pub fn writer(
        &self,
        track: TrackId,
        separator: &str,
        sample_rate_hz: u32,
        channels: usize,
    ) -> Result<StemWriter, StemStoreError> {
        let dir = self.dir(track, separator);
        if channels == 0 {
            return Err(io(&dir, "no channels"));
        }
        std::fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
        let meta_path = dir.join("entry.json");
        if meta_path.exists() {
            std::fs::remove_file(&meta_path).map_err(|e| io(&meta_path, e))?;
        }
        let streams = STORED_STEMS
            .iter()
            .map(|&stem| Ok((stem, FlacStream::new(&dir, channels, sample_rate_hz)?)))
            .collect::<Result<_, StemStoreError>>()?;
        Ok(StemWriter {
            dir,
            separator: separator.to_owned(),
            rate: sample_rate_hz,
            channels,
            streams,
        })
    }
}

impl StemWriter {
    /// Appends the next piece of `stem` (one slice per channel, all the same length). Stems
    /// that are not stored are ignored.
    pub fn push(&mut self, stem: Stem, channels: &[&[f32]]) -> Result<(), StemStoreError> {
        if channels.len() != self.channels {
            return Err(io(
                &self.dir,
                format!("{} channels, expected {}", channels.len(), self.channels),
            ));
        }
        match self.streams.iter_mut().find(|(s, _)| *s == stem) {
            Some((_, stream)) => stream.push(&self.dir, channels, STREAM_SCALE),
            None => Ok(()),
        }
    }

    /// Writes the files and then `entry.json`. Every stored stem must have the same length.
    pub fn finish(self) -> Result<(), StemStoreError> {
        let frames = self.streams.first().map_or(0, |(_, s)| s.frames);
        if self.streams.iter().any(|(_, s)| s.frames != frames) {
            return Err(io(&self.dir, "stems differ in length"));
        }
        let mut scales = Vec::with_capacity(self.streams.len());
        for (stem, stream) in self.streams {
            let path = self.dir.join(format!("{}.flac", stem.name()));
            let bytes = stream.finish(&path)?;
            write_atomic(&path, &bytes)?;
            scales.push((stem, STREAM_SCALE));
        }
        let meta = EntryMeta {
            format: STEM_FORMAT,
            separator: self.separator,
            sample_rate_hz: self.rate,
            channels: self.channels as u32,
            frames: frames as u64,
            scales,
        };
        let meta_path = self.dir.join("entry.json");
        let json = serde_json::to_vec_pretty(&meta).map_err(|e| io(&meta_path, e))?;
        write_atomic(&self.dir.join("used"), now_unix_ms().to_string().as_bytes())?;
        write_atomic(&meta_path, &json)
    }
}

impl StemStore for FsStemStore {
    fn load(
        &self,
        track: TrackId,
        separator: &str,
        mix_rate_hz: u32,
        mix: &[Vec<f32>],
    ) -> Result<Option<StemAudio>, StemStoreError> {
        let dir = self.dir(track, separator);
        let meta_path = dir.join("entry.json");
        let Ok(text) = std::fs::read_to_string(&meta_path) else {
            return Ok(None);
        };
        let meta: EntryMeta = serde_json::from_str(&text).map_err(|e| corrupt(&meta_path, e))?;
        if meta.format != STEM_FORMAT {
            return Ok(None);
        }
        let frames = mix.first().map_or(0, Vec::len);
        if meta.sample_rate_hz != mix_rate_hz
            || meta.channels as usize != mix.len()
            || meta.frames != frames as u64
            || mix.iter().any(|c| c.len() != frames)
        {
            return Err(corrupt(
                &dir,
                format!(
                    "stored for {} Hz, {} channels, {} frames; the file decodes to {mix_rate_hz} Hz, \
                     {} channels, {frames} frames",
                    meta.sample_rate_hz,
                    meta.channels,
                    meta.frames,
                    mix.len()
                ),
            ));
        }
        let mut other: Vec<Vec<f32>> = mix.to_vec();
        let mut stems = Vec::with_capacity(4);
        for stem in STORED_STEMS {
            let scale = meta
                .scales
                .iter()
                .find(|(s, _)| *s == stem)
                .map(|(_, k)| *k)
                .ok_or_else(|| corrupt(&meta_path, format!("no scale for {}", stem.name())))?;
            let path = dir.join(format!("{}.flac", stem.name()));
            let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
            let (rate, mut channels) = decode_flac(&path, bytes)?;
            if rate != meta.sample_rate_hz
                || channels.len() != mix.len()
                || channels.iter().any(|c| c.len() < frames)
            {
                return Err(corrupt(&path, "shape differs from entry.json"));
            }
            for ch in &mut channels {
                ch.truncate(frames);
            }
            for (ch, rest) in channels.iter_mut().zip(other.iter_mut()) {
                for (v, r) in ch.iter_mut().zip(rest.iter_mut()) {
                    *v *= scale;
                    *r -= *v;
                }
            }
            stems.push((stem, channels));
        }
        stems.push((Stem::Other, other));
        self.mark_used_at(track, separator, now_unix_ms())?;
        Ok(Some(StemAudio {
            sample_rate_hz: mix_rate_hz,
            stems,
        }))
    }

    fn save(
        &self,
        track: TrackId,
        separator: &str,
        stems: &StemAudio,
    ) -> Result<(), StemStoreError> {
        let dir = self.dir(track, separator);
        let mut shape: Option<(usize, usize)> = None;
        for stem in STORED_STEMS {
            let channels = stems
                .get(stem)
                .ok_or_else(|| io(&dir, format!("no {} stem to store", stem.name())))?;
            let frames = channels.first().map_or(0, Vec::len);
            if channels.is_empty() || channels.iter().any(|c| c.len() != frames) {
                return Err(io(&dir, format!("{}: ragged channels", stem.name())));
            }
            if shape.is_some_and(|s| s != (channels.len(), frames)) {
                return Err(io(&dir, "stems differ in shape"));
            }
            shape = Some((channels.len(), frames));
        }
        let (channel_count, frames) = shape.unwrap_or((0, 0));
        std::fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
        // Invalidate any previous entry before replacing its files.
        let meta_path = dir.join("entry.json");
        if meta_path.exists() {
            std::fs::remove_file(&meta_path).map_err(|e| io(&meta_path, e))?;
        }
        let mut scales = Vec::with_capacity(STORED_STEMS.len());
        for stem in STORED_STEMS {
            let channels = stems.get(stem).unwrap_or_default();
            let scale = scale_for(channels);
            let path = dir.join(format!("{}.flac", stem.name()));
            let bytes = encode_flac(&path, channels, scale, stems.sample_rate_hz)?;
            write_atomic(&path, &bytes)?;
            scales.push((stem, scale));
        }
        let meta = EntryMeta {
            format: STEM_FORMAT,
            separator: separator.to_owned(),
            sample_rate_hz: stems.sample_rate_hz,
            channels: channel_count as u32,
            frames: frames as u64,
            scales,
        };
        let json = serde_json::to_vec_pretty(&meta).map_err(|e| io(&meta_path, e))?;
        write_atomic(&dir.join("used"), now_unix_ms().to_string().as_bytes())?;
        write_atomic(&meta_path, &json)
    }
}

#[cfg(test)]
mod tests {
    use dj_core::ids::Digest;

    use super::*;

    /// Deterministic noise-like signal.
    fn signal(seed: u32, frames: usize, amp: f32) -> Vec<f32> {
        let mut x = seed.wrapping_mul(2_654_435_761).max(1);
        (0..frames)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                amp * ((x as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect()
    }

    fn stems(frames: usize) -> StemAudio {
        let mut stems = Vec::new();
        for (i, stem) in Stem::ALL.into_iter().enumerate() {
            // Drums peak above full scale: stored with a scale, not clipped.
            let amp = if stem == Stem::Drums { 1.7 } else { 0.3 };
            let seed = 10 * i as u32;
            stems.push((
                stem,
                vec![signal(seed + 1, frames, amp), signal(seed + 2, frames, amp)],
            ));
        }
        StemAudio {
            sample_rate_hz: 44_100,
            stems,
        }
    }

    fn mix_of(audio: &StemAudio) -> Vec<Vec<f32>> {
        let frames = audio.stems[0].1[0].len();
        let mut mix = vec![vec![0.0f32; frames]; 2];
        for (_, channels) in &audio.stems {
            for (m, c) in mix.iter_mut().zip(channels) {
                for (a, b) in m.iter_mut().zip(c) {
                    *a += b;
                }
            }
        }
        mix
    }

    fn residual_db(a: &[Vec<f32>], b: &[Vec<f32>]) -> f64 {
        let (mut err, mut sig) = (0.0f64, 0.0f64);
        for (x, y) in a.iter().zip(b) {
            for (p, q) in x.iter().zip(y) {
                err += f64::from(p - q).powi(2);
                sig += f64::from(*q).powi(2);
            }
        }
        10.0 * (err.max(1e-30) / sig).log10()
    }

    fn track(name: &str) -> TrackId {
        TrackId(Digest::of_bytes(name.as_bytes()))
    }

    #[test]
    fn three_stems_round_trip_and_four_sum_to_the_mix() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsStemStore::new(tmp.path());
        let audio = stems(200_000);
        let mix = mix_of(&audio);
        let t = track("a");
        assert!(store.load(t, "sep:1", 44_100, &mix).unwrap().is_none());
        store.save(t, "sep:1", &audio).unwrap();
        let loaded = store.load(t, "sep:1", 44_100, &mix).unwrap().unwrap();
        assert_eq!(loaded.sample_rate_hz, 44_100);
        assert_eq!(
            loaded.stems.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
            [Stem::Vocals, Stem::Drums, Stem::Bass, Stem::Other]
        );
        for stem in STORED_STEMS {
            let original = audio.get(stem).unwrap();
            let step = scale_for(original) / FULL_SCALE;
            for (a, b) in loaded.get(stem).unwrap().iter().zip(original) {
                let worst = a
                    .iter()
                    .zip(b)
                    .map(|(x, y)| (x - y).abs())
                    .fold(0.0, f32::max);
                assert!(worst <= step, "{}: {worst} > one step {step}", stem.name());
            }
        }
        let summed = mix_of(&loaded);
        let r = residual_db(&summed, &mix);
        assert!(r < -90.0, "four stems vs the mix: {r:.1} dB");
        // Another separator is another entry; another format is not read.
        assert!(store.load(t, "sep:2", 44_100, &mix).unwrap().is_none());
        assert!(store.dir(t, "sep:1").starts_with(tmp.path().join("v2")));
    }

    #[test]
    fn saving_is_deterministic() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsStemStore::new(tmp.path());
        let audio = stems(10_000);
        store.save(track("a"), "s", &audio).unwrap();
        store.save(track("b"), "s", &audio).unwrap();
        for stem in STORED_STEMS {
            let file = format!("{}.flac", stem.name());
            assert_eq!(
                std::fs::read(store.dir(track("a"), "s").join(&file)).unwrap(),
                std::fs::read(store.dir(track("b"), "s").join(&file)).unwrap()
            );
        }
    }

    /// Written in pieces of any size, an entry is the same files and loads like a saved one.
    #[test]
    fn a_streamed_entry_matches_however_it_is_cut() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsStemStore::new(tmp.path());
        let audio = stems(50_000);
        let mix = mix_of(&audio);
        for (name, piece) in [
            ("whole", 50_000),
            ("odd", 1_000),
            ("blocks", 4_096),
            ("tiny", 7),
        ] {
            let mut w = store.writer(track(name), "s", 44_100, 2).unwrap();
            let mut at = 0;
            while at < 50_000 {
                let end = (at + piece).min(50_000);
                for (stem, channels) in &audio.stems {
                    let cut: Vec<&[f32]> = channels.iter().map(|c| &c[at..end]).collect();
                    w.push(*stem, &cut).unwrap();
                }
                at = end;
            }
            w.finish().unwrap();
        }
        for stem in STORED_STEMS {
            let file = format!("{}.flac", stem.name());
            let whole = std::fs::read(store.dir(track("whole"), "s").join(&file)).unwrap();
            for name in ["odd", "blocks", "tiny"] {
                assert_eq!(
                    std::fs::read(store.dir(track(name), "s").join(&file)).unwrap(),
                    whole,
                    "{name} {file}"
                );
            }
        }
        let loaded = store
            .load(track("odd"), "s", 44_100, &mix)
            .unwrap()
            .unwrap();
        for stem in STORED_STEMS {
            let step = STREAM_SCALE / FULL_SCALE;
            for (a, b) in loaded
                .get(stem)
                .unwrap()
                .iter()
                .zip(audio.get(stem).unwrap())
            {
                let worst = a
                    .iter()
                    .zip(b)
                    .map(|(x, y)| (x - y).abs())
                    .fold(0.0, f32::max);
                assert!(worst <= step, "{}: {worst} > one step {step}", stem.name());
            }
        }
        let r = residual_db(&mix_of(&loaded), &mix);
        assert!(r < -90.0, "four stems vs the mix: {r:.1} dB");
        // Unequal lengths are refused; an unfinished entry does not exist.
        let mut w = store.writer(track("short"), "s", 44_100, 2).unwrap();
        w.push(Stem::Vocals, &[&[0.1; 10], &[0.1; 10]]).unwrap();
        assert!(w.push(Stem::Drums, &[&[0.1; 10]]).is_err());
        assert!(w.finish().is_err());
        assert!(
            store
                .load(track("short"), "s", 44_100, &mix)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn incomplete_mismatched_and_corrupt_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsStemStore::new(tmp.path());
        let audio = stems(8_000);
        let mix = mix_of(&audio);
        let t = track("a");
        store.save(t, "s", &audio).unwrap();
        // The file decodes to another shape: the entry is not trusted.
        let short: Vec<Vec<f32>> = mix.iter().map(|c| c[..7_000].to_vec()).collect();
        assert!(matches!(
            store.load(t, "s", 44_100, &short),
            Err(StemStoreError::Corrupt(_))
        ));
        assert!(matches!(
            store.load(t, "s", 48_000, &mix),
            Err(StemStoreError::Corrupt(_))
        ));
        // A damaged stem file.
        let dir = store.dir(t, "s");
        std::fs::write(dir.join("bass.flac"), b"not flac").unwrap();
        assert!(matches!(
            store.load(t, "s", 44_100, &mix),
            Err(StemStoreError::Corrupt(_))
        ));
        // Without its commit marker an entry does not exist.
        std::fs::remove_file(dir.join("entry.json")).unwrap();
        assert!(store.load(t, "s", 44_100, &mix).unwrap().is_none());
        assert!(store.entries().unwrap().is_empty());
        // Missing stems are refused at save time.
        let partial = StemAudio {
            sample_rate_hz: 44_100,
            stems: audio.stems[..1].to_vec(),
        };
        assert!(store.save(t, "s", &partial).is_err());
    }

    #[test]
    fn the_cap_evicts_the_least_recently_used_and_keeps_the_plan() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsStemStore::new(tmp.path());
        let audio = stems(4_000);
        let names = ["old", "middle", "new", "planned"];
        for (i, name) in names.iter().enumerate() {
            store.save(track(name), "s", &audio).unwrap();
            // "planned" is the oldest of all, but it is in the current plan.
            let at = if *name == "planned" {
                1
            } else {
                1_000 * (i as u64 + 1)
            };
            store.mark_used_at(track(name), "s", at).unwrap();
        }
        let each = store.entries().unwrap()[0].bytes;
        assert_eq!(store.size_bytes().unwrap(), 4 * each);
        let keep: HashSet<TrackId> = [track("planned")].into();
        // Room for two: the two used longest ago that are not planned go, oldest first.
        let ev = store.enforce_cap(2 * each, &keep).unwrap();
        let removed: Vec<TrackId> = ev.removed.iter().map(|e| e.track).collect();
        assert_eq!(removed, [track("old"), track("middle")]);
        assert_eq!(ev.bytes_before, 4 * each);
        assert_eq!(ev.bytes_after, 2 * each);
        // Under a cap of zero only the planned track survives.
        let ev = store.enforce_cap(0, &keep).unwrap();
        assert_eq!(ev.removed.len(), 1);
        assert_eq!(ev.removed[0].track, track("new"));
        let left: Vec<TrackId> = store.entries().unwrap().iter().map(|e| e.track).collect();
        assert_eq!(left, [track("planned")]);
        // Loading marks an entry used.
        let mix = mix_of(&audio);
        store
            .load(track("planned"), "s", 44_100, &mix)
            .unwrap()
            .unwrap();
        assert!(store.entries().unwrap()[0].used_unix_ms > 1);
    }
}
