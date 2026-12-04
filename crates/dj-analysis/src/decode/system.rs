//! The macOS system decoder: AudioToolbox's `ExtAudioFile` for AAC-LC, HE-AAC and ALAC
//! (ADR 0039). No AAC decoder is compiled into our binary for these: the one that ships with
//! the operating system decodes them.

use std::path::Path;
use std::sync::mpsc::SyncSender;

use dj_core::analysis::TrackTags;
use dj_core::decode::{DecodeError, DecodedAudio, Decoder, PieceSink, StreamInfo, StreamProbe};

use super::ffi::{ExtFile, os_build};
use super::{SymphoniaDecoder, protected};

/// Frames decoded per call: about 93 ms at 44.1 kHz.
const PIECE_FRAMES: usize = 4096;

/// What the decoding thread sends first.
struct Start {
    rate: u32,
    channels: usize,
    packet_table: bool,
    codec: String,
}

/// From the decoding thread: the format, then interleaved pieces.
enum Message {
    Start(Start),
    Piece(Vec<f32>),
}

/// The decoding thread: opens `path`, sends its format, then every piece, interleaved.
/// Stops at the end, at an error (sent), or when the receiver is gone.
fn produce(path: &Path, tx: &SyncSender<Result<Message, DecodeError>>) {
    let mut file = match ExtFile::open(path) {
        Ok(f) => f,
        Err(e) => {
            let _ = tx.send(Err(DecodeError::Unsupported(e.to_string())));
            return;
        }
    };
    let format = file.format();
    let channels = format.channels as usize;
    let rate = format.sample_rate_hz.round();
    if rate < 1.0 || rate > f64::from(u32::MAX) || (format.sample_rate_hz - rate).abs() > 1e-6 {
        let _ = tx.send(Err(DecodeError::Unsupported(format!(
            "sample rate {}",
            format.sample_rate_hz
        ))));
        return;
    }
    let start = Start {
        rate: rate as u32,
        channels,
        packet_table: format.packet_table,
        codec: codec_name(format.format_id),
    };
    if tx.send(Ok(Message::Start(start))).is_err() {
        return;
    }
    loop {
        let mut buf = vec![0f32; PIECE_FRAMES * channels];
        match file.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => {
                buf.truncate(n * channels);
                if tx.send(Ok(Message::Piece(buf))).is_err() {
                    return;
                }
            }
            Err(e) => {
                let _ = tx.send(Err(DecodeError::Corrupt(e.to_string())));
                return;
            }
        }
    }
}

/// Decodes `.m4a`, `.mp4` and `.aac` files with AudioToolbox, trimming the encoder delay and
/// padding by the file's packet table (gapless). Tags are read by symphonia's MP4 reader (the
/// container, not the codec). Protected files are refused before AudioToolbox sees them.
#[derive(Debug, Clone)]
pub struct AudioToolboxDecoder {
    id: String,
}

impl AudioToolboxDecoder {
    /// The decoder of the running system, or `None` where AudioToolbox is not available (off
    /// macOS, or the OS build cannot be read). Its id carries the OS build (`26A434`): the
    /// system decoder changes with the system, and analyses made by another build are redone
    /// (ADR 0009, 0039).
    pub fn new() -> Option<Self> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        os_build().map(|build| Self {
            id: format!("audiotoolbox-{build}"),
        })
    }
}

/// A codec's name for reports, from its four-character code.
fn codec_name(id: [u8; 4]) -> String {
    match &id {
        b"aac " => "aac".to_owned(),
        b"aach" => "he-aac".to_owned(),
        b"aacp" => "he-aac-v2".to_owned(),
        b"alac" => "alac".to_owned(),
        other => String::from_utf8_lossy(other).trim().to_owned(),
    }
}

impl Decoder for AudioToolboxDecoder {
    fn id(&self) -> &str {
        &self.id
    }

    fn handles_extension(&self, extension: &str) -> bool {
        matches!(extension, "m4a" | "mp4" | "aac" | "alac")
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

    /// Opens the file without decoding it: its rate, and its length from the packet table.
    fn probe(&self, path: &Path) -> Result<StreamProbe, DecodeError> {
        if protected::is_protected(path)? {
            return Err(DecodeError::Protected);
        }
        let format = ExtFile::open(path)
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?
            .format();
        let rate = format.sample_rate_hz.round();
        if rate < 1.0 || rate > f64::from(u32::MAX) {
            return Err(DecodeError::Unsupported(format!(
                "sample rate {}",
                format.sample_rate_hz
            )));
        }
        Ok(StreamProbe {
            sample_rate_hz: rate as u32,
            frames: format.frames,
        })
    }

    fn decode_pieces(
        &self,
        path: &Path,
        sink: &mut PieceSink<'_>,
    ) -> Result<StreamInfo, DecodeError> {
        // Never hand a protected file to the system: refuse it from its own bytes first.
        if protected::is_protected(path)? {
            return Err(DecodeError::Protected);
        }
        if !path.is_file() {
            return Err(DecodeError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{} not found", path.display()),
            )));
        }
        // AudioToolbox's results depend on where the caller's stack happens to be: the same
        // file decoded from different call depths differed in the last bits of most samples
        // (measured on AAC-LC and HE-AAC, a period of four frames of depth). So the decoding
        // always runs on a thread of its own, whose stack is in the same state at every read,
        // and hands the pieces back over a channel: one file decodes to the same samples
        // whoever asks (analysis, playback, a window).
        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Message, DecodeError>>(4);
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("audiotoolbox".to_owned())
                .spawn_scoped(scope, move || produce(path, &tx))?;
            let mut start: Option<Start> = None;
            let mut planar: Vec<Vec<f32>> = Vec::new();
            let mut frames = 0usize;
            // Leaving early (an error, or the sink stops) drops `rx`; the thread then stops at
            // its next send and the scope joins it.
            for message in rx {
                match message? {
                    Message::Start(s) => {
                        planar = vec![Vec::with_capacity(PIECE_FRAMES); s.channels];
                        start = Some(s);
                    }
                    Message::Piece(interleaved) => {
                        let Some(s) = &start else {
                            return Err(DecodeError::Corrupt("audio before its format".to_owned()));
                        };
                        let n = interleaved.len() / s.channels;
                        for (c, dst) in planar.iter_mut().enumerate() {
                            dst.clear();
                            dst.extend(interleaved.chunks_exact(s.channels).map(|f| f[c]));
                        }
                        let piece: Vec<&[f32]> = planar.iter().map(Vec::as_slice).collect();
                        sink(s.rate, &piece)?;
                        frames += n;
                    }
                }
            }
            let Some(s) = start else {
                return Err(DecodeError::Corrupt("no audio decoded".to_owned()));
            };
            if frames == 0 {
                return Err(DecodeError::Corrupt("no audio decoded".to_owned()));
            }
            Ok(StreamInfo {
                sample_rate_hz: s.rate,
                channels: s.channels,
                frames,
                gapless_trimmed: s.packet_table,
                codec: s.codec,
            })
        })
    }

    fn read_tags(&self, path: &Path) -> Result<TrackTags, DecodeError> {
        if protected::is_protected(path)? {
            return Err(DecodeError::Protected);
        }
        SymphoniaDecoder.read_tags(path)
    }
}
