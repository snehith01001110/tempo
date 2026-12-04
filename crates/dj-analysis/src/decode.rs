//! Decoding: which decoder reads which file ([`ROUTES`], ADR 0039), symphonia for most formats,
//! the system's AudioToolbox for AAC and ALAC, and protected files refused.

use std::fs::File;
use std::ops::ControlFlow;
use std::path::Path;

use dj_core::analysis::{TagSource, TagValue, TrackTags};
use dj_core::decode::{
    DecodeError, DecodedAudio, Decoder, PieceSink, StreamInfo, StreamProbe, WindowSink,
};
use dj_core::music::{CirclePosition, Key, Mode, PitchClass};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, RawValue, StandardTag, Tag};
use symphonia::core::units::Timestamp;

mod ffi;
mod protected;
mod system;

pub use protected::is_protected;
pub use system::AudioToolboxDecoder;

/// Who reads a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// symphonia, compiled into the binary (MP3, WAV, FLAC, Ogg Vorbis, AIFF).
    Symphonia,
    /// The operating system's decoder (AudioToolbox): AAC-LC, HE-AAC, ALAC. Never compiled in.
    System,
    /// Refused without decoding: protected by DRM.
    Protected,
}

/// Which decoder handles which file, by extension (lowercase, without the dot): the one table
/// (ADR 0039). AAC goes to the system in every build; symphonia's own AAC decoder is compiled
/// in only with the `symphonia-aac` feature, for systems without AudioToolbox, and never in
/// the sellable build.
pub const ROUTES: &[(&str, Route)] = &[
    ("mp3", Route::Symphonia),
    ("wav", Route::Symphonia),
    ("wave", Route::Symphonia),
    ("flac", Route::Symphonia),
    ("ogg", Route::Symphonia),
    ("oga", Route::Symphonia),
    ("aif", Route::Symphonia),
    ("aiff", Route::Symphonia),
    ("m4a", Route::System),
    ("mp4", Route::System),
    ("aac", Route::System),
    ("alac", Route::System),
    ("m4p", Route::Protected),
];

/// The route for an extension (any case), if the file is audio we know.
pub fn route(extension: &str) -> Option<Route> {
    let ext = extension.to_ascii_lowercase();
    ROUTES.iter().find(|(e, _)| *e == ext).map(|&(_, r)| r)
}

/// The route for a path, by its extension.
fn route_of(path: &Path) -> Option<Route> {
    path.extension().and_then(|e| e.to_str()).and_then(route)
}

/// The decoder of this build and system: [`ROUTES`] applied. Analysis and playback both use
/// it, so they see identical PCM. Its id names both decoders (and the OS build), so a system
/// update re-analyses (ADR 0009, 0039).
#[derive(Debug, Clone)]
pub struct FileDecoder {
    id: String,
    system: Option<AudioToolboxDecoder>,
}

impl Default for FileDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl FileDecoder {
    /// The decoder for this machine: AudioToolbox for the system route where it exists.
    pub fn new() -> Self {
        Self::with_system(AudioToolboxDecoder::new())
    }

    /// With an explicit system decoder (`None`: the system route is unavailable, and AAC
    /// files are decoded by symphonia only with the `symphonia-aac` feature).
    pub fn with_system(system: Option<AudioToolboxDecoder>) -> Self {
        let id = match &system {
            Some(s) => format!("{}+{}", SymphoniaDecoder::ID, s.id()),
            None if cfg!(feature = "symphonia-aac") => format!("{}+aac", SymphoniaDecoder::ID),
            None => SymphoniaDecoder::ID.to_owned(),
        };
        Self { id, system }
    }

    /// The id of the decoder that reads `path`: symphonia's or the system's. Cached beat-model
    /// output is keyed by it, so a file the system decodes gets the model run again after a
    /// system update.
    pub fn decoder_id_for(&self, path: &Path) -> &str {
        match (route_of(path), &self.system) {
            (Some(Route::System), Some(s)) => s.id(),
            _ => SymphoniaDecoder::ID,
        }
    }

    fn pick(&self, path: &Path) -> Result<&dyn Decoder, DecodeError> {
        match route_of(path) {
            Some(Route::Protected) => Err(DecodeError::Protected),
            Some(Route::System) => match &self.system {
                Some(s) => Ok(s),
                None if cfg!(feature = "symphonia-aac") => {
                    if is_protected(path)? {
                        Err(DecodeError::Protected)
                    } else {
                        Ok(&SymphoniaDecoder)
                    }
                }
                None => Err(DecodeError::Unsupported(
                    "AAC and ALAC need the system's decoder (macOS)".to_owned(),
                )),
            },
            Some(Route::Symphonia) => Ok(&SymphoniaDecoder),
            None => Err(DecodeError::Unsupported(format!(
                "not an audio file we read: {}",
                path.display()
            ))),
        }
    }
}

/// The process's [`FileDecoder`], made once (reading the OS build is a system call).
pub fn file_decoder() -> &'static FileDecoder {
    static DECODER: std::sync::OnceLock<FileDecoder> = std::sync::OnceLock::new();
    DECODER.get_or_init(FileDecoder::new)
}

impl Decoder for FileDecoder {
    fn id(&self) -> &str {
        &self.id
    }

    fn handles_extension(&self, extension: &str) -> bool {
        route(extension).is_some()
    }

    fn decode(&self, path: &Path) -> Result<DecodedAudio, DecodeError> {
        self.pick(path)?.decode(path)
    }

    fn decode_pieces(
        &self,
        path: &Path,
        sink: &mut PieceSink<'_>,
    ) -> Result<StreamInfo, DecodeError> {
        self.pick(path)?.decode_pieces(path, sink)
    }

    fn probe(&self, path: &Path) -> Result<StreamProbe, DecodeError> {
        self.pick(path)?.probe(path)
    }

    fn decode_pieces_from(
        &self,
        path: &Path,
        from: u64,
        sink: &mut WindowSink<'_>,
    ) -> Result<(), DecodeError> {
        self.pick(path)?.decode_pieces_from(path, from, sink)
    }

    fn read_tags(&self, path: &Path) -> Result<TrackTags, DecodeError> {
        self.pick(path)?.read_tags(path)
    }
}

/// Decodes with symphonia 0.6 (gapless trimming on). On its own it reads whatever its compiled
/// features allow; [`FileDecoder`] decides which files it gets.
#[derive(Debug, Default, Clone, Copy)]
pub struct SymphoniaDecoder;

impl SymphoniaDecoder {
    /// Identity recorded in analysis provenance.
    pub const ID: &'static str = "symphonia-0.6.1";

    fn open(path: &Path) -> Result<Box<dyn FormatReader>, DecodeError> {
        let file = File::open(path)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| match e {
                SymError::IoError(io) => DecodeError::Io(io),
                other => DecodeError::Unsupported(other.to_string()),
            })
    }
}

impl SymphoniaDecoder {
    /// Decodes from frame `from` on (see [`Decoder::decode_pieces_from`]); from 0 it is the
    /// whole-file decode every other method is defined by. Further in, it seeks to
    /// [`PREROLL_FRAMES`] before `from` where the container's timestamps count frames, decodes
    /// from there and discards up to `from`, so codecs that carry state from one packet to the
    /// next (MP3, AAC, Vorbis) have it back. Where the timestamps do not count frames, or the
    /// seek fails, it decodes from the beginning and counts.
    ///
    /// The frame count after a seek comes from the packets' timestamps. A file with damaged
    /// packets before `from` (which the whole decode skips without counting) is therefore
    /// read from where its timestamps say; such a file is not otherwise sample-exact either.
    fn stream(
        path: &Path,
        from: u64,
        sink: &mut WindowSink<'_>,
    ) -> Result<StreamInfo, DecodeError> {
        let mut format = Self::open(path)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| DecodeError::Unsupported("no audio track".to_owned()))?;
        let track_id = track.id;
        let gapless_info = track.delay.is_some() || track.padding.is_some();
        let frames_tick = track.time_base.is_some_and(|tb| {
            tb.numer.get() == 1
                && track
                    .codec_params
                    .as_ref()
                    .and_then(|p| p.audio())
                    .and_then(|p| p.sample_rate)
                    == Some(tb.denom.get())
        });
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| DecodeError::Unsupported("no audio codec parameters".to_owned()))?
            .clone();
        let mut decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default().gapless(true))
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        let codec = decoder.codec_info().short_name.to_owned();

        // Where the next decoded frame sits in the whole decode: counted from 0, or (after a
        // seek) read from each packet's timestamp.
        let target = from.saturating_sub(PREROLL_FRAMES);
        let mut seeked = false;
        if target > 0 && frames_tick {
            let to = SeekTo::Timestamp {
                ts: Timestamp::from(target as i64),
                track_id,
            };
            if format.seek(SeekMode::Accurate, to).is_ok() {
                decoder.reset();
                seeked = true;
            } else {
                format = Self::open(path)?;
            }
        }

        let mut channels = 0usize;
        let mut frames = 0usize;
        let mut at = 0i64;
        let mut sample_rate = params.sample_rate.unwrap_or(0);
        let mut scratch: Vec<Vec<f32>> = Vec::new();
        let mut decode_errors = 0usize;
        loop {
            let packet = match format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => break,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    break;
                }
                Err(e) => return Err(DecodeError::Corrupt(e.to_string())),
            };
            if packet.track_id != track_id {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(buf) => {
                    sample_rate = buf.spec().rate();
                    buf.copy_to_vecs_planar::<f32>(&mut scratch);
                    if channels == 0 {
                        channels = scratch.len();
                    }
                    if scratch.len() != channels {
                        return Err(DecodeError::Corrupt(
                            "channel count changed mid-stream".to_owned(),
                        ));
                    }
                    let n = scratch.first().map_or(0, Vec::len);
                    if seeked {
                        at = packet.pts.get() + packet.trim_start.get() as i64;
                    }
                    let skip = (from as i64 - at).clamp(0, n as i64) as usize;
                    at += n as i64;
                    frames += n - skip;
                    if n > skip {
                        let piece: Vec<&[f32]> = scratch.iter().map(|c| &c[skip..]).collect();
                        if sink(sample_rate, &piece)?.is_break() {
                            break;
                        }
                    }
                }
                // A damaged packet is skipped, as players do; too many means a broken file.
                Err(SymError::DecodeError(_)) => {
                    decode_errors += 1;
                    if decode_errors > 50 {
                        return Err(DecodeError::Corrupt("too many damaged packets".to_owned()));
                    }
                }
                Err(e) => return Err(DecodeError::Corrupt(e.to_string())),
            }
        }
        if channels == 0 || (frames == 0 && from == 0) || sample_rate == 0 {
            return Err(DecodeError::Corrupt("no audio decoded".to_owned()));
        }
        Ok(StreamInfo {
            sample_rate_hz: sample_rate,
            channels,
            frames,
            gapless_trimmed: gapless_info,
            codec,
        })
    }
}

/// Frames decoded and discarded before a window's start after a seek: enough for every
/// supported codec's state (an MP3 bit reservoir and filter bank, an AAC or Vorbis overlap)
/// to be what a decode from the beginning would have left, many times over.
const PREROLL_FRAMES: u64 = 16_384;

/// Whether `b` starts like a JPEG or PNG image.
fn is_image(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF]) || b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A])
}

/// File names (without extension, any case) of a folder's cover image.
const COVER_NAMES: [&str; 3] = ["cover", "folder", "front"];

/// A track's artwork (ADR 0028): the picture embedded in the file (the front cover first),
/// else an image beside it named `cover`, `folder` or `front` (`.jpg`, `.jpeg`, `.png`, any
/// case). Only JPEG and PNG, judged by the bytes themselves; nothing over `max_bytes`.
pub fn artwork(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    let fits = |b: &[u8]| is_image(b) && b.len() as u64 <= max_bytes;
    if let Ok(mut format) = SymphoniaDecoder::open(path) {
        let mut metadata = format.metadata();
        if let Some(rev) = metadata.skip_to_latest() {
            let visuals: Vec<_> = rev
                .media
                .visuals
                .iter()
                .chain(rev.per_track.iter().flat_map(|t| t.metadata.visuals.iter()))
                .collect();
            let front = visuals.iter().find(|v| {
                matches!(
                    v.usage,
                    Some(symphonia::core::meta::StandardVisualKey::FrontCover)
                ) && fits(&v.data)
            });
            if let Some(v) = front.or_else(|| visuals.iter().find(|v| fits(&v.data))) {
                return Some(v.data.to_vec());
            }
        }
    }
    let dir = path.parent()?;
    let mut entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for name in COVER_NAMES {
        for e in &entries {
            let p = e.path();
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or_default();
            if stem.eq_ignore_ascii_case(name)
                && ["jpg", "jpeg", "png"]
                    .iter()
                    .any(|x| ext.eq_ignore_ascii_case(x))
                && e.metadata().is_ok_and(|m| m.len() <= max_bytes)
                && let Ok(b) = std::fs::read(&p)
                && fits(&b)
            {
                return Some(b);
            }
        }
    }
    None
}

impl Decoder for SymphoniaDecoder {
    fn id(&self) -> &str {
        Self::ID
    }

    fn handles_extension(&self, extension: &str) -> bool {
        route(extension) == Some(Route::Symphonia)
    }

    fn decode(&self, path: &Path) -> Result<DecodedAudio, DecodeError> {
        let mut channels: Vec<Vec<f32>> = Vec::new();
        let info = self.decode_pieces(path, &mut |_, piece| {
            if channels.is_empty() {
                channels = vec![Vec::new(); piece.len()];
            }
            for (dst, src) in channels.iter_mut().zip(piece) {
                dst.extend_from_slice(src);
            }
            Ok(())
        })?;
        Ok(DecodedAudio {
            sample_rate_hz: info.sample_rate_hz,
            channels,
            gapless_trimmed: info.gapless_trimmed,
            codec: info.codec,
        })
    }

    fn decode_pieces(
        &self,
        path: &Path,
        sink: &mut PieceSink<'_>,
    ) -> Result<StreamInfo, DecodeError> {
        Self::stream(path, 0, &mut |rate, piece| {
            sink(rate, piece).map(|()| ControlFlow::Continue(()))
        })
    }

    fn probe(&self, path: &Path) -> Result<StreamProbe, DecodeError> {
        let format = Self::open(path)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| DecodeError::Unsupported("no audio track".to_owned()))?;
        let rate = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .and_then(|p| p.sample_rate)
            .ok_or_else(|| DecodeError::Unsupported("no sample rate".to_owned()))?;
        Ok(StreamProbe {
            sample_rate_hz: rate,
            frames: track.num_frames,
        })
    }

    fn decode_pieces_from(
        &self,
        path: &Path,
        from: u64,
        sink: &mut WindowSink<'_>,
    ) -> Result<(), DecodeError> {
        Self::stream(path, from, sink).map(|_| ())
    }

    fn read_tags(&self, path: &Path) -> Result<TrackTags, DecodeError> {
        let mut format = Self::open(path)?;
        let mut tags = TrackTags::default();
        let mut metadata = format.metadata();
        let Some(revision) = metadata.skip_to_latest() else {
            return Ok(tags);
        };
        let all = revision.media.tags.iter().chain(
            revision
                .per_track
                .iter()
                .flat_map(|t| t.metadata.tags.iter()),
        );
        for tag in all {
            absorb_tag(&mut tags, tag);
        }
        Ok(tags)
    }
}

fn raw_text(value: &RawValue) -> Option<String> {
    match value {
        RawValue::String(s) => Some(s.as_str().to_owned()),
        RawValue::StringList(list) => list.first().cloned(),
        RawValue::UnsignedInt(n) => Some(n.to_string()),
        RawValue::SignedInt(n) => Some(n.to_string()),
        RawValue::Float(f) => Some(f.to_string()),
        _ => None,
    }
}

fn absorb_tag(tags: &mut TrackTags, tag: &Tag) {
    let key = tag.raw.key.to_ascii_lowercase();
    let text = raw_text(&tag.raw.value);
    match &tag.std {
        Some(StandardTag::TrackTitle(s)) if tags.title.is_none() => {
            tags.title = Some(s.as_str().to_owned());
        }
        Some(StandardTag::Artist(s)) if tags.artist.is_none() => {
            tags.artist = Some(s.as_str().to_owned());
        }
        Some(StandardTag::Album(s)) if tags.album.is_none() => {
            tags.album = Some(s.as_str().to_owned());
        }
        Some(StandardTag::AlbumArtist(s)) if tags.album_artist.is_none() => {
            tags.album_artist = Some(s.as_str().to_owned());
        }
        Some(StandardTag::Genre(s)) if tags.genre.is_none() => {
            tags.genre = Some(s.as_str().to_owned());
        }
        Some(
            StandardTag::ReleaseYear(y)
            | StandardTag::RecordingYear(y)
            | StandardTag::OriginalReleaseYear(y)
            | StandardTag::OriginalRecordingYear(y),
        ) if tags.year.is_none() => {
            tags.year = Some(i32::from(*y));
        }
        Some(
            StandardTag::ReleaseDate(s)
            | StandardTag::RecordingDate(s)
            | StandardTag::OriginalReleaseDate(s)
            | StandardTag::OriginalRecordingDate(s),
        ) if tags.year.is_none() => {
            tags.year = parse_year(s);
        }
        _ => {}
    }
    let Some(text) = text else { return };
    let bpm_source = match key.as_str() {
        "tbpm" | "tbp" => Some(TagSource::Id3Tbpm),
        "tmpo" => Some(TagSource::Mp4Tmpo),
        "bpm" => Some(TagSource::VorbisBpm),
        _ => None,
    };
    let key_source = match key.as_str() {
        "tkey" | "tke" => Some(TagSource::Id3Tkey),
        k if k.ends_with("initialkey") && k.starts_with("----") => Some(TagSource::Mp4InitialKey),
        "initialkey" | "key" => Some(TagSource::VorbisKey),
        _ => None,
    };
    if let (Some(source), None) = (bpm_source, &tags.bpm) {
        tags.bpm = Some(TagValue {
            parsed: parse_bpm(&text),
            raw: text.clone(),
            source,
        });
    }
    if let (Some(source), None) = (key_source, &tags.key) {
        tags.key = Some(TagValue {
            parsed: parse_key(&text),
            raw: text,
            source,
        });
    }
}

/// The year a date tag starts with (`2019`, `2019-05-03`, `2019/05`); years outside
/// 1000..=9999 are rejected.
pub fn parse_year(text: &str) -> Option<i32> {
    let digits: String = text
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.len() != 4 {
        return None;
    }
    digits.parse().ok()
}

/// Parses a BPM tag (`124`, `124.00`, `124,5`). Values outside 20..=400 are rejected.
pub fn parse_bpm(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (20.0..=400.0).contains(&value).then_some(value)
}

/// Parses a key tag in the common notations: `Am`, `A minor`, `A min`, `F#m`, `Gb`, `Ebmin`,
/// `C`, `C major`, Open Key (`1m`, `1d`), and the number-and-letter codes (`8A`, `8B`).
pub fn parse_key(text: &str) -> Option<Key> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(code) = t.parse::<CirclePosition>() {
        return Some(Key::from_circle_position(code));
    }
    let mut chars = t.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let natural = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: String = chars.collect();
    let (accidental, rest) = if let Some(r) = rest.strip_prefix('#').or(rest.strip_prefix('♯')) {
        (1, r)
    } else if let Some(r) = rest.strip_prefix('b').or(rest.strip_prefix('♭')) {
        (-1, r)
    } else {
        (0, rest.as_str())
    };
    let suffix = rest.trim().to_ascii_lowercase();
    let mode = match suffix.as_str() {
        "" | "maj" | "major" | "dur" => Mode::Major,
        "m" | "min" | "minor" | "moll" => Mode::Minor,
        _ => return None,
    };
    Some(Key::new(PitchClass::wrapping(natural + accidental), mode))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(tonic: i32, mode: Mode) -> Key {
        Key::new(PitchClass::wrapping(tonic), mode)
    }

    #[test]
    fn year_tags() {
        assert_eq!(parse_year("2019"), Some(2019));
        assert_eq!(parse_year(" 2019-05-03"), Some(2019));
        assert_eq!(parse_year("2019/05"), Some(2019));
        assert_eq!(parse_year("19"), None);
        assert_eq!(parse_year("May 2019"), None);
        assert_eq!(parse_year(""), None);
    }

    #[test]
    fn bpm_tags() {
        assert_eq!(parse_bpm("124"), Some(124.0));
        assert_eq!(parse_bpm(" 124.00 "), Some(124.0));
        assert_eq!(parse_bpm("124,5"), Some(124.5));
        assert_eq!(parse_bpm("0"), None);
        assert_eq!(parse_bpm("fast"), None);
    }

    #[test]
    fn key_tags() {
        assert_eq!(parse_key("Am"), Some(key(9, Mode::Minor)));
        assert_eq!(parse_key("8A"), Some(key(9, Mode::Minor)));
        assert_eq!(parse_key("8B"), Some(key(0, Mode::Major)));
        assert_eq!(parse_key("C"), Some(key(0, Mode::Major)));
        assert_eq!(parse_key("F#m"), Some(key(6, Mode::Minor)));
        assert_eq!(parse_key("Ebmin"), Some(key(3, Mode::Minor)));
        assert_eq!(parse_key("Bb major"), Some(key(10, Mode::Major)));
        assert_eq!(parse_key("1d"), Some(key(0, Mode::Major)));
        assert_eq!(parse_key("1m"), Some(key(9, Mode::Minor)));
        assert_eq!(parse_key("2d"), Some(key(7, Mode::Major)));
        assert_eq!(parse_key("H"), None);
        assert_eq!(parse_key(""), None);
    }
}
