//! Decoding and tag reading on the committed MP3 fixtures (see fixtures/mp3/README.md).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use dj_analysis::decode::SymphoniaDecoder;
use dj_core::analysis::TagSource;
use dj_core::decode::Decoder;
use dj_core::music::{Key, Mode, PitchClass};

fn mp3(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/mp3")
        .join(name)
}

const SOURCE_FRAMES: usize = 1_035_284;

#[test]
fn gapless_encodes_decode_to_the_source_length() {
    for name in ["mp3_source_124.cbr128.mp3", "mp3_source_124.vbr4.mp3"] {
        let audio = SymphoniaDecoder.decode(&mp3(name)).unwrap();
        assert_eq!(audio.sample_rate_hz, 44_100, "{name}");
        assert_eq!(audio.channels.len(), 2, "{name}");
        assert_eq!(audio.frames(), SOURCE_FRAMES, "{name}");
        assert!(audio.gapless_trimmed, "{name}");
    }
}

#[test]
fn encode_without_lame_tag_keeps_delay_and_padding() {
    let audio = SymphoniaDecoder
        .decode(&mp3("mp3_source_124.cbr128.nolametag.mp3"))
        .unwrap();
    assert_eq!(audio.frames(), 1_036_800);
    assert!(!audio.gapless_trimmed);
}

#[test]
fn tags_are_read_as_hints_with_their_source() {
    let am = Key::new(PitchClass::wrapping(9), Mode::Minor);
    let cases = [
        (
            "mp3_source_124.cbr128.mp3",
            "124",
            Some(124.0),
            "Am",
            Some(am),
        ),
        (
            "mp3_source_124.vbr4.mp3",
            "124.00",
            Some(124.0),
            "8A",
            Some(am),
        ),
        (
            "mp3_source_124.cbr128.nolametag.mp3",
            "248",
            Some(248.0),
            "C",
            Some(Key::new(PitchClass::wrapping(0), Mode::Major)),
        ),
    ];
    for (name, bpm_raw, bpm, key_raw, key) in cases {
        let tags = SymphoniaDecoder.read_tags(&mp3(name)).unwrap();
        let b = tags.bpm.expect("bpm tag");
        assert_eq!(
            (b.raw.as_str(), b.parsed, b.source),
            (bpm_raw, bpm, TagSource::Id3Tbpm)
        );
        let k = tags.key.expect("key tag");
        assert_eq!(
            (k.raw.as_str(), k.parsed, k.source),
            (key_raw, key, TagSource::Id3Tkey)
        );
        assert_eq!(tags.artist.as_deref(), Some("dj-fixtures"), "{name}");
        assert!(tags.title.is_some(), "{name}");
    }
}

#[test]
fn missing_and_unsupported_files_are_errors() {
    assert!(SymphoniaDecoder.decode(&mp3("does-not-exist.mp3")).is_err());
    let readme = mp3("README.md");
    assert!(SymphoniaDecoder.decode(&readme).is_err());
}

#[test]
fn artwork_is_read_from_the_file_or_its_folder() {
    let mp3 = |name: &str| {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/mp3")
            .join(name)
    };
    let cover = dj_analysis::decode::artwork(&mp3("mp3_source_124.cover.mp3"), 1 << 20)
        .expect("an embedded cover");
    assert!(cover.starts_with(&[0x89, b'P', b'N', b'G']));
    assert!(
        dj_analysis::decode::artwork(&mp3("mp3_source_124.cover.mp3"), 10).is_none(),
        "too large"
    );
    // No embedded cover and no cover file beside it.
    assert!(dj_analysis::decode::artwork(&mp3("mp3_source_124.vbr4.mp3"), 1 << 20).is_none());
    // A folder image.
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(mp3("mp3_source_124.vbr4.mp3"), dir.path().join("a.mp3")).unwrap();
    std::fs::write(
        dir.path().join("Folder.JPG"),
        [0xFF, 0xD8, 0xFF, 0xE0, 1, 2],
    )
    .unwrap();
    let b = dj_analysis::decode::artwork(&dir.path().join("a.mp3"), 1 << 20).unwrap();
    assert_eq!(b[..3], [0xFF, 0xD8, 0xFF]);
    // Something named like a cover that is not an image is ignored.
    std::fs::write(dir.path().join("Folder.JPG"), b"<script>").unwrap();
    assert!(dj_analysis::decode::artwork(&dir.path().join("a.mp3"), 1 << 20).is_none());
}
