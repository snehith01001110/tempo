//! Tags and title words (AN-06): every tag the library reads, from ID3v2 (the committed tagged
//! MP3), and title words from the title tag or, without one, from the file name by its path. FLAC, Ogg and
//! MP4 tags reach the same code through symphonia's standard tags. A WAV's INFO chunk is read
//! by symphonia 0.6.1 and then dropped (its reader keeps only external metadata), so a WAV's
//! tags are unknown: shown here, and its title words come from its file name.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use dj_analysis::Analyzer;
use dj_analysis::decode::SymphoniaDecoder;
use dj_core::config::{AnalysisConfig, BeatTrackerChoice};
use dj_core::decode::Decoder;
use dj_core::ids::{Digest, TrackId};

fn mp3(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/mp3")
        .join(name)
}

#[test]
fn every_tag_is_read_from_id3() {
    let tags = SymphoniaDecoder
        .read_tags(&mp3("mp3_source_124.tagged.mp3"))
        .unwrap();
    assert_eq!(
        tags.title.as_deref(),
        Some("Night Drive (Radio Edit) feat. Somebody Else")
    );
    assert_eq!(tags.artist.as_deref(), Some("dj-fixtures"));
    assert_eq!(tags.album.as_deref(), Some("Test Album"));
    assert_eq!(tags.album_artist.as_deref(), Some("Various Fixtures"));
    assert_eq!(tags.year, Some(2019));
    assert_eq!(tags.genre.as_deref(), Some("House"));
    assert_eq!(tags.bpm, None);
    assert_eq!(tags.key, None);
    // A file without them: unknown, not guessed.
    let plain = SymphoniaDecoder
        .read_tags(&mp3("mp3_source_124.cover.mp3"))
        .unwrap();
    assert_eq!(
        (plain.album_artist, plain.year, plain.genre),
        (None, None, None)
    );
}

/// A 16-bit stereo WAV of `seconds` of a quiet tone, with a LIST INFO chunk holding `info`
/// (before the data, as most programs write it).
fn wav_with_info(path: &Path, seconds: u32, info: &[(&[u8; 4], &str)]) {
    let rate = 44_100u32;
    let frames = rate * seconds;
    let mut data = Vec::with_capacity(frames as usize * 4);
    for i in 0..frames {
        let s = ((f64::from(i) * 220.0 * std::f64::consts::TAU / f64::from(rate)).sin() * 3000.0)
            as i16;
        data.extend_from_slice(&s.to_le_bytes());
        data.extend_from_slice(&s.to_le_bytes());
    }
    let mut list = b"INFO".to_vec();
    for (id, text) in info {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        if bytes.len() % 2 == 1 {
            bytes.push(0);
        }
        list.extend_from_slice(*id);
        list.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        list.extend_from_slice(&bytes);
    }
    let mut out = b"RIFF".to_vec();
    let body = 4 + (8 + 16) + (8 + list.len()) + (8 + data.len());
    out.extend_from_slice(&(body as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"LIST");
    out.extend_from_slice(&(list.len() as u32).to_le_bytes());
    out.extend_from_slice(&list);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    std::fs::write(path, out).unwrap();
}

#[test]
fn a_wav_has_no_tags_we_can_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tagged.wav");
    wav_with_info(
        &path,
        2,
        &[(b"INAM", "Lights Out"), (b"IART", "Invented Artist")],
    );
    let tags = SymphoniaDecoder.read_tags(&path).unwrap();
    assert_eq!(
        (tags.title, tags.artist),
        (None, None),
        "symphonia now keeps a WAV's INFO chunk: read it (AN-06)"
    );
}

fn analyzer() -> Analyzer {
    Analyzer::new(
        AnalysisConfig {
            beat_tracker: BeatTrackerChoice::Dsp,
            ..AnalysisConfig::default()
        },
        None,
    )
}

#[test]
fn title_words_come_from_the_title_tag_else_the_file_name() {
    let dir = tempfile::tempdir().unwrap();
    let id = TrackId(Digest::of_bytes(b"t"));
    // The tag wins over the file name.
    let tagged = dir.path().join("Something_Else.mp3");
    std::fs::copy(mp3("mp3_source_124.tagged.mp3"), &tagged).unwrap();
    let (a, _) = analyzer()
        .analyze_file(&SymphoniaDecoder, &tagged, id)
        .unwrap();
    assert_eq!(a.title_words, ["night", "drive"]);
    assert_eq!(
        a.tags.genre.as_deref(),
        Some("House"),
        "tags stay in the analysis"
    );
    // No title tag: none in the analysis (it belongs to the audio, whatever the file is
    // called); the file name gives them where the path is known, underscores as spaces.
    let untitled = dir.path().join("Tonight_In_The_City (Club Mix).wav");
    wav_with_info(&untitled, 8, &[(b"IART", "Invented Artist")]);
    let (b, _) = analyzer()
        .analyze_file(&SymphoniaDecoder, &untitled, id)
        .unwrap();
    assert!(b.title_words.is_empty());
    assert_eq!(b.tags.title, None, "the file name is not a title tag");
    assert_eq!(
        dj_core::words::file_name_words(&untitled),
        ["tonight", "city"]
    );
}
