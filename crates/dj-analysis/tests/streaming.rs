//! Analysis decodes a file in pieces and never holds it whole (PF-02). These tests hold it to
//! giving exactly what analysing the whole decoded file gives.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use dj_analysis::Analyzer;
use dj_analysis::decode::SymphoniaDecoder;
use dj_core::config::{AnalysisConfig, BeatTrackerChoice};
use dj_core::decode::Decoder;
use dj_core::ids::{Digest, TrackId};
use dj_fixtures::{WavFormat, write_fixture};

fn mp3(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/mp3")
        .join(name)
}

/// The pieces `decode_pieces` hands over, joined, are what `decode` returns.
fn pieces_join_to_the_whole(path: &Path) {
    let whole = SymphoniaDecoder.decode(path).unwrap();
    let mut joined: Vec<Vec<f32>> = Vec::new();
    let mut pieces = 0;
    let info = SymphoniaDecoder
        .decode_pieces(path, &mut |rate, piece| {
            assert_eq!(rate, whole.sample_rate_hz);
            if joined.is_empty() {
                joined = vec![Vec::new(); piece.len()];
            }
            for (j, p) in joined.iter_mut().zip(piece) {
                j.extend_from_slice(p);
            }
            pieces += 1;
            Ok(())
        })
        .unwrap();
    assert!(pieces > 10, "{}: {pieces} pieces", path.display());
    assert_eq!(joined, whole.channels, "{}", path.display());
    assert_eq!(info.frames, whole.frames());
    assert_eq!(info.channels, whole.channels.len());
    assert_eq!(info.sample_rate_hz, whole.sample_rate_hz);
    assert_eq!(info.gapless_trimmed, whole.gapless_trimmed);
    assert_eq!(info.codec, whole.codec);
}

/// Analysing the file as it decodes gives exactly the analysis of the whole decoded file.
fn streaming_analysis_is_the_whole_analysis(path: &Path) {
    let cfg = AnalysisConfig {
        beat_tracker: BeatTrackerChoice::Dsp,
        ..AnalysisConfig::default()
    };
    let id = TrackId(Digest::of_bytes(b"streaming"));
    let (streamed, _) = Analyzer::new(cfg.clone(), None)
        .analyze_file(&SymphoniaDecoder, path, id)
        .unwrap();
    let audio = SymphoniaDecoder.decode(path).unwrap();
    let tags = SymphoniaDecoder.read_tags(path).unwrap_or_default();
    let (whole, _) = Analyzer::new(cfg, None)
        .analyze_decoded(&audio, tags, id, SymphoniaDecoder::ID)
        .unwrap();
    assert_eq!(streamed, whole, "{}", path.display());
}

#[test]
fn mp3_pieces_and_analysis_match_the_whole_file() {
    for name in ["mp3_source_124.cbr128.mp3", "mp3_source_124.vbr4.mp3"] {
        pieces_join_to_the_whole(&mp3(name));
        streaming_analysis_is_the_whole_analysis(&mp3(name));
    }
}

#[test]
fn wav_at_48k_pieces_and_analysis_match_the_whole_file() {
    // 48 kHz: the mono signal is resampled to the analysis rate.
    let dir = tempfile::tempdir().unwrap();
    let spec = dj_fixtures::find("house_48k_124").unwrap();
    let rendered = dj_fixtures::render(&spec);
    assert_eq!(rendered.truth.sample_rate_hz, 48_000);
    let path = write_fixture(dir.path(), &rendered, WavFormat::Pcm16).unwrap();
    pieces_join_to_the_whole(&path);
    streaming_analysis_is_the_whole_analysis(&path);
}
