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

/// A 16-bit FLAC stream encoded block by block as samples arrive, each frame written to disk
/// as soon as it is made (beside the file, `<file>.frames`): nothing that grows with the track
/// is held, neither the samples nor the compressed bytes (ST-04's job, streamed). Whole blocks
/// only: flacenc records a short last block as the stream's minimum block size, which
/// symphonia's reader then fails to sync on, so the end is padded with silence (`entry.json`
/// holds the true length).
struct FlacStream {
    /// The file it becomes.
    path: PathBuf,
    /// The frames encoded so far (`<file>.frames`), removed when the stream is dropped.
    frames_path: PathBuf,
    frames_file: Option<std::io::BufWriter<std::fs::File>>,
    config: flacenc::error::Verified<flacenc::config::Encoder>,
    stream: flacenc::component::Stream,
    fill: (flacenc::source::FrameBuf, flacenc::source::Context),
    channels: usize,
    /// Interleaved samples of the block being filled.
    pending: Vec<i32>,
    /// One encoded frame, written out and cleared.
    bytes: flacenc::bitsink::ByteSink,
    blocks: usize,
    frames: usize,
}

/// `path` with `suffix` appended to its file name.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

impl Drop for FlacStream {
    fn drop(&mut self) {
        // Finished or abandoned, the frames' scratch file goes.
        self.frames_file = None;
        let _ = std::fs::remove_file(&self.frames_path);
    }
}

impl FlacStream {
    /// A stream that becomes the file `path`.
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
        let frames_path = with_suffix(path, ".frames");
        let file = std::fs::File::create(&frames_path).map_err(|e| io(&frames_path, e))?;
        Ok(Self {
            path: path.to_owned(),
            frames_path,
            frames_file: Some(std::io::BufWriter::new(file)),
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
    fn push(&mut self, channels: &[&[f32]], scale: f32) -> Result<(), StemStoreError> {
        let n = channels.first().map_or(0, |c| c.len());
        if channels.len() != self.channels || channels.iter().any(|c| c.len() != n) {
            return Err(io(&self.path, "ragged or miscounted channels"));
        }
        for i in 0..n {
            for ch in channels {
                self.pending.push(quantize(ch[i], scale));
            }
            if self.pending.len() == BLOCK_SIZE * self.channels {
                self.encode_block()?;
            }
        }
        self.frames += n;
        Ok(())
    }

    fn encode_block(&mut self) -> Result<(), StemStoreError> {
        use flacenc::source::Fill;
        use std::io::Write;
        let path = &self.path;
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
        // A frame ends on a byte boundary (FLAC pads it before its checksum).
        let out = self
            .frames_file
            .as_mut()
            .ok_or_else(|| fail(&"already finished"))?;
        out.write_all(self.bytes.as_slice())
            .map_err(|e| io(&self.frames_path, e))?;
        self.bytes.clear();
        self.pending.clear();
        self.blocks += 1;
        Ok(())
    }

    /// Pads the last block, then writes the file (its header, then the frames) under a
    /// temporary name and renames it into place.
    fn finish(mut self) -> Result<(), StemStoreError> {
        use std::io::Write;
        if !self.pending.is_empty() || self.blocks == 0 {
            self.pending.resize(BLOCK_SIZE * self.channels, 0);
            self.encode_block()?;
        }
        if let Some(mut f) = self.frames_file.take() {
            f.flush().map_err(|e| io(&self.frames_path, e))?;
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
            .map_err(|e| io(&self.path, format!("FLAC encoding: {e:?}")))?;
        let tmp = with_suffix(&self.path, ".tmp");
        let file = std::fs::File::create(&tmp).map_err(|e| io(&tmp, e))?;
        let mut out = std::io::BufWriter::new(file);
        out.write_all(sink.as_slice()).map_err(|e| io(&tmp, e))?;
        let mut frames =
            std::fs::File::open(&self.frames_path).map_err(|e| io(&self.frames_path, e))?;
        std::io::copy(&mut frames, &mut out).map_err(|e| io(&tmp, e))?;
        out.flush().map_err(|e| io(&tmp, e))?;
        drop(out);
        std::fs::rename(&tmp, &self.path).map_err(|e| io(&self.path, e))
    }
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

/// A FLAC file this store wrote, decoded as it is read: [`FlacPull::take`] hands out exactly the
/// frames asked for, holding no more than one packet beyond them.
struct FlacPull {
    path: PathBuf,
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    track_id: u32,
    rate: u32,
    /// The last packet, planar, and how much of it was taken.
    packet: Vec<Vec<f32>>,
    taken: usize,
    ended: bool,
}

impl FlacPull {
    fn open(path: &Path) -> Result<Self, StemStoreError> {
        let file = std::fs::File::open(path).map_err(|e| io(path, e))?;
        // A plain stream, as `decode_flac` reads them (no search for trailing tags).
        let source = ReadOnlySource::new(std::io::BufReader::new(file));
        let mss = MediaSourceStream::new(Box::new(source), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("flac");
        let format = symphonia::default::get_probe()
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
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| corrupt(path, e))?;
        Ok(Self {
            path: path.to_owned(),
            format,
            decoder,
            track_id,
            rate: params.sample_rate.unwrap_or(0),
            packet: Vec::new(),
            taken: 0,
            ended: false,
        })
    }

    /// Decodes the next packet into `self.packet`; false at the end of the stream.
    fn refill(&mut self) -> Result<bool, StemStoreError> {
        while !self.ended {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => break,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    break;
                }
                Err(e) => return Err(corrupt(&self.path, format!("packet: {e}"))),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let buf = self
                .decoder
                .decode(&packet)
                .map_err(|e| corrupt(&self.path, format!("decode: {e}")))?;
            self.rate = buf.spec().rate();
            buf.copy_to_vecs_planar::<f32>(&mut self.packet);
            self.taken = 0;
            return Ok(true);
        }
        self.ended = true;
        Ok(false)
    }

    /// Fills each channel of `out` with the next `n` frames; fewer only at the end of the
    /// stream (the count is returned).
    fn take(&mut self, n: usize, out: &mut [Vec<f32>]) -> Result<usize, StemStoreError> {
        for c in out.iter_mut() {
            c.clear();
        }
        let mut got = 0;
        while got < n {
            let left = self.packet.first().map_or(0, Vec::len) - self.taken;
            if left == 0 {
                if !self.refill()? {
                    break;
                }
                if self.packet.len() != out.len() {
                    return Err(corrupt(&self.path, "channel count differs from entry.json"));
                }
                continue;
            }
            let k = left.min(n - got);
            for (dst, src) in out.iter_mut().zip(&self.packet) {
                dst.extend_from_slice(&src[self.taken..self.taken + k]);
            }
            self.taken += k;
            got += k;
        }
        Ok(got)
    }
}

/// One stem's planar channels.
pub type StemChannels = (Stem, Vec<Vec<f32>>);

/// A stored entry read in step with its file, piece by piece: the separation job measures a
/// track's stems (layer, waveforms, residual) this way without loading them whole (ST-04's job,
/// streamed). Made by [`FsStemStore::pieces`].
pub struct StemPieces {
    dir: PathBuf,
    rate: u32,
    channels: usize,
    frames: u64,
    at: u64,
    /// The stored stems: each one's scale and reader.
    readers: Vec<(Stem, f32, FlacPull)>,
    /// The four stems of the last piece, in [`StemStore::load`]'s order.
    out: Vec<StemChannels>,
}

impl FsStemStore {
    /// `track`'s stored stems by `separator`, to be read in step with the decoded file
    /// ([`StemPieces::next`]), or `None` if there is no entry of the current format. Marks
    /// the entry used, as [`StemStore::load`] does.
    pub fn pieces(
        &self,
        track: TrackId,
        separator: &str,
    ) -> Result<Option<StemPieces>, StemStoreError> {
        let Some(stored) = self.stored(track, separator)? else {
            return Ok(None);
        };
        let channels = stored.channels as usize;
        let mut readers = Vec::with_capacity(stored.files.len());
        for (stem, path, scale) in &stored.files {
            let r = FlacPull::open(path)?;
            if r.rate != stored.sample_rate_hz {
                return Err(corrupt(path, "rate differs from entry.json"));
            }
            readers.push((*stem, *scale, r));
        }
        let out = STORED_STEMS
            .iter()
            .chain(&[Stem::Other])
            .map(|&s| (s, vec![Vec::new(); channels]))
            .collect();
        Ok(Some(StemPieces {
            dir: self.dir(track, separator),
            rate: stored.sample_rate_hz,
            channels,
            frames: stored.frames,
            at: 0,
            readers,
            out,
        }))
    }
}

impl StemPieces {
    /// The track's length in frames, as stored.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// The rate the stems are stored at (the file's own).
    pub fn sample_rate_hz(&self) -> u32 {
        self.rate
    }

    /// Channels, as stored (the file's own).
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// The four stems over the span of `mix`, the file's next decoded piece (planar, at
    /// `rate`): sample for sample what [`StemStore::load`] gives for that span (the three
    /// stored, scaled; `other` the mix minus the three, computed in the same order).
    pub fn next(&mut self, rate: u32, mix: &[&[f32]]) -> Result<&[StemChannels], StemStoreError> {
        let n = mix.first().map_or(0, |c| c.len());
        if rate != self.rate
            || mix.len() != self.channels
            || mix.iter().any(|c| c.len() != n)
            || self.at + n as u64 > self.frames
        {
            return Err(corrupt(
                &self.dir,
                format!(
                    "stored for {} Hz, {} channels, {} frames; the file decodes to {rate} Hz, \
                     {} channels, at least {} frames",
                    self.rate,
                    self.channels,
                    self.frames,
                    mix.len(),
                    self.at + n as u64
                ),
            ));
        }
        let Some(((_, other), stored)) = self.out.split_last_mut() else {
            return Ok(&self.out);
        };
        for (o, m) in other.iter_mut().zip(mix) {
            o.clear();
            o.extend_from_slice(m);
        }
        for ((_, scale, reader), (_, channels)) in self.readers.iter_mut().zip(stored.iter_mut()) {
            if reader.take(n, channels)? != n {
                return Err(corrupt(&reader.path, "shorter than entry.json"));
            }
            for (ch, rest) in channels.iter_mut().zip(other.iter_mut()) {
                for (v, r) in ch.iter_mut().zip(rest.iter_mut()) {
                    *v *= *scale;
                    *r -= *v;
                }
            }
        }
        self.at += n as u64;
        Ok(&self.out)
    }

    /// Checks that the file decoded to the stored length.
    pub fn finish(self) -> Result<(), StemStoreError> {
        if self.at != self.frames {
            return Err(corrupt(
                &self.dir,
                format!(
                    "stored for {} frames; the file decodes to {}",
                    self.frames, self.at
                ),
            ));
        }
        Ok(())
    }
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
    /// Each stored stem, its scale and its stream.
    streams: Vec<(Stem, f32, FlacStream)>,
}

impl FsStemStore {
    /// Starts writing `track`'s stored stems by `separator`, at the file's rate and channel
    /// count, each quantized at [`STREAM_SCALE`]. Any existing entry is invalidated first.
    pub fn writer(
        &self,
        track: TrackId,
        separator: &str,
        sample_rate_hz: u32,
        channels: usize,
    ) -> Result<StemWriter, StemStoreError> {
        let scales = STORED_STEMS.map(|s| (s, STREAM_SCALE));
        self.writer_with_scales(track, separator, sample_rate_hz, channels, &scales)
    }

    /// As [`FsStemStore::writer`], each stored stem quantized at its scale in `scales` (1, or
    /// its peak when that exceeds full scale, as [`StemStore::save`] chooses): for stems whose
    /// peak is known before they are written (stems another program made, read twice).
    pub fn writer_with_scales(
        &self,
        track: TrackId,
        separator: &str,
        sample_rate_hz: u32,
        channels: usize,
        scales: &[(Stem, f32)],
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
            .map(|&stem| {
                let scale = scales
                    .iter()
                    .find(|(s, _)| *s == stem)
                    .map(|(_, k)| *k)
                    .ok_or_else(|| io(&dir, format!("no scale for {}", stem.name())))?;
                let path = dir.join(format!("{}.flac", stem.name()));
                Ok((
                    stem,
                    scale,
                    FlacStream::new(&path, channels, sample_rate_hz)?,
                ))
            })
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
        match self.streams.iter_mut().find(|(s, _, _)| *s == stem) {
            Some((_, scale, stream)) => stream.push(channels, *scale),
            None => Ok(()),
        }
    }

    /// Writes the files and then `entry.json`. Every stored stem must have the same length.
    pub fn finish(self) -> Result<(), StemStoreError> {
        let frames = self.streams.first().map_or(0, |(_, _, s)| s.frames);
        if self.streams.iter().any(|(_, _, s)| s.frames != frames) {
            return Err(io(&self.dir, "stems differ in length"));
        }
        let mut scales = Vec::with_capacity(self.streams.len());
        for (stem, scale, stream) in self.streams {
            stream.finish()?;
            scales.push((stem, scale));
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
        let (channel_count, _) = shape.unwrap_or((0, 0));
        let scales = STORED_STEMS.map(|s| (s, scale_for(stems.get(s).unwrap_or_default())));
        let mut w = self.writer_with_scales(
            track,
            separator,
            stems.sample_rate_hz,
            channel_count,
            &scales,
        )?;
        for stem in STORED_STEMS {
            let channels: Vec<&[f32]> = stems
                .get(stem)
                .unwrap_or_default()
                .iter()
                .map(Vec::as_slice)
                .collect();
            w.push(stem, &channels)?;
        }
        w.finish()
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

    /// The stored files are the format: how they are written (whole, in pieces, through a
    /// file on disk) never changes their bytes. Pinned from ST-03's writer.
    #[test]
    fn the_stored_bytes_do_not_change() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsStemStore::new(tmp.path());
        let audio = stems(30_000);
        store.save(track("saved"), "s", &audio).unwrap();
        let mut w = store.writer(track("streamed"), "s", 44_100, 2).unwrap();
        for (stem, channels) in &audio.stems {
            let cut: Vec<&[f32]> = channels.iter().map(|c| c.as_slice()).collect();
            w.push(*stem, &cut).unwrap();
        }
        w.finish().unwrap();
        let mut got = Vec::new();
        for name in ["saved", "streamed"] {
            for stem in STORED_STEMS {
                let file = format!("{}.flac", stem.name());
                let bytes = std::fs::read(store.dir(track(name), "s").join(&file)).unwrap();
                got.push(format!("{name}/{file} {}", Digest::of_bytes(&bytes)));
            }
        }
        assert_eq!(
            got,
            [
                "saved/vocals.flac 8eb6c7ea22b7991b24aa323c482d9af57aac77b82febdbb8ef89bfa622115f0d",
                "saved/drums.flac 1a588806705986ba7f108bdfb87d22f70e1bafda8b6ebe3bb2c46940c39112bd",
                "saved/bass.flac f6506697e7aa9afdff95d6ae8dd25a351dad590ce9831137cf97c4eacc4c76b5",
                "streamed/vocals.flac 77c70b3ee4b3613ab3b78774db56948f947af7216f674f51c867dcd563960f82",
                "streamed/drums.flac d5480dccb39fbe35e27797321187a0e4c0386e2513226c42347f482d49ac3e87",
                "streamed/bass.flac 57b1af1d9b769860bef08e6f9e5553fb0eafbb113356ec8e22f7526ca090ed2c",
            ]
        );
    }

    /// Read in step with the file, in pieces of any size, an entry is bit for bit what
    /// `load` gives; a file that decodes longer or shorter than the entry is refused.
    #[test]
    fn stems_read_in_pieces_are_the_loaded_stems() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsStemStore::new(tmp.path());
        let audio = stems(30_000);
        let mix = mix_of(&audio);
        let t = track("a");
        assert!(store.pieces(t, "s").unwrap().is_none());
        store.save(t, "s", &audio).unwrap();
        let whole = store.load(t, "s", 44_100, &mix).unwrap().unwrap();
        for piece in [30_000, 4_096, 1_000, 7] {
            let mut p = store.pieces(t, "s").unwrap().unwrap();
            assert_eq!((p.frames(), p.sample_rate_hz()), (30_000, 44_100));
            let mut got: Vec<(Stem, Vec<Vec<f32>>)> = Vec::new();
            let mut at = 0;
            while at < 30_000 {
                let end = (at + piece).min(30_000);
                let cut: Vec<&[f32]> = mix.iter().map(|c| &c[at..end]).collect();
                let four = p.next(44_100, &cut).unwrap();
                if got.is_empty() {
                    got = four
                        .iter()
                        .map(|(s, c)| (*s, vec![Vec::new(); c.len()]))
                        .collect();
                }
                for ((_, dst), (_, src)) in got.iter_mut().zip(four) {
                    for (d, s) in dst.iter_mut().zip(src) {
                        d.extend_from_slice(s);
                    }
                }
                at = end;
            }
            p.finish().unwrap();
            assert_eq!(got, whole.stems, "pieces of {piece}");
        }
        // Longer, shorter, or at another rate than stored.
        let mut p = store.pieces(t, "s").unwrap().unwrap();
        let long: Vec<Vec<f32>> = mix
            .iter()
            .map(|c| [c.as_slice(), &[0.0]].concat())
            .collect();
        let cut: Vec<&[f32]> = long.iter().map(Vec::as_slice).collect();
        assert!(p.next(44_100, &cut).is_err());
        let mut p = store.pieces(t, "s").unwrap().unwrap();
        let cut: Vec<&[f32]> = mix.iter().map(|c| &c[..100]).collect();
        assert!(p.next(48_000, &cut).is_err());
        p.next(44_100, &cut).unwrap();
        assert!(p.finish().is_err());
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
