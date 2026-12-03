//! The system decoder (AudioToolbox) on the committed AAC and ALAC fixtures, the routing table,
//! and protected files (see fixtures/m4a/README.md and ADR 0039). macOS only.
#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use dj_analysis::decode::{AudioToolboxDecoder, FileDecoder, Route, SymphoniaDecoder, route};
use dj_core::decode::{DecodeError, Decoder};

fn m4a(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/m4a")
        .join(name)
}

/// The source WAV's length: every encode, trimmed by its packet table, decodes to exactly it.
const SOURCE_FRAMES: usize = 1_035_284;

const FILES: [(&str, &str, usize); 3] = [
    ("mp3_source_124.aac128.m4a", "aac", 2),
    ("mp3_source_124.heaac48.m4a", "he-aac", 2),
    ("mp3_source_124.alac.m4a", "alac", 1),
];

#[test]
fn every_encode_decodes_to_the_source_length() {
    let decoder = FileDecoder::new();
    for (name, codec, channels) in FILES {
        let audio = decoder.decode(&m4a(name)).unwrap();
        assert_eq!(audio.sample_rate_hz, 44_100, "{name}");
        assert_eq!(audio.channels.len(), channels, "{name}");
        assert_eq!(audio.frames(), SOURCE_FRAMES, "{name}");
        assert!(audio.gapless_trimmed, "{name}");
        assert_eq!(audio.codec, codec, "{name}");
        let peak = audio.channels[0].iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.1, "{name}: peak {peak}");
    }
}

#[test]
fn the_same_file_decodes_to_identical_samples_twice() {
    let decoder = FileDecoder::new();
    for (name, ..) in FILES {
        let a = decoder.decode(&m4a(name)).unwrap();
        let b = decoder.decode(&m4a(name)).unwrap();
        assert!(
            a.channels
                .iter()
                .zip(&b.channels)
                .all(|(x, y)| x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits())),
            "{name}"
        );
    }
}

#[test]
fn pieces_join_to_the_whole_decode() {
    let decoder = FileDecoder::new();
    for (name, ..) in FILES {
        let whole = decoder.decode(&m4a(name)).unwrap();
        let mut joined: Vec<Vec<f32>> = Vec::new();
        let mut pieces = 0;
        let info = decoder
            .decode_pieces(&m4a(name), &mut |rate, piece| {
                assert_eq!(rate, 44_100);
                if joined.is_empty() {
                    joined = vec![Vec::new(); piece.len()];
                }
                for (d, s) in joined.iter_mut().zip(piece) {
                    d.extend_from_slice(s);
                }
                pieces += 1;
                Ok(())
            })
            .unwrap();
        assert!(pieces > 100, "{name}: {pieces} pieces");
        assert_eq!(info.frames, SOURCE_FRAMES);
        assert!(
            joined == whole.channels,
            "{name}: the pieces differ from the whole decode"
        );
    }
}

/// Lag (in frames, within ±`max`) at which `b` best matches `a`.
fn best_lag(a: &[f32], b: &[f32], max: i64) -> i64 {
    let mut best = (f64::MIN, 0);
    for lag in -max..=max {
        let mut sum = 0.0f64;
        for (i, &x) in a
            .iter()
            .enumerate()
            .skip(max as usize)
            .take(a.len() - 2 * max as usize)
        {
            let j = i as i64 + lag;
            sum += f64::from(x) * f64::from(b[j as usize]);
        }
        if sum > best.0 {
            best = (sum, lag);
        }
    }
    best.1
}

#[test]
fn lossy_encodes_line_up_with_the_lossless_one() {
    // The encoder delay is trimmed: AAC-LC and HE-AAC line up with ALAC to the frame.
    let decoder = FileDecoder::new();
    let alac = decoder.decode(&m4a("mp3_source_124.alac.m4a")).unwrap();
    let reference = &alac.channels[0][200_000..210_000];
    for name in ["mp3_source_124.aac128.m4a", "mp3_source_124.heaac48.m4a"] {
        let audio = decoder.decode(&m4a(name)).unwrap();
        let mono = audio.to_mono();
        let lag = best_lag(reference, &mono[200_000..210_000], 300);
        println!("{name}: {lag} frames from the lossless decode");
        assert!(lag.abs() <= 44, "{name}: {lag} frames off");
    }
}

#[test]
fn the_id_names_the_system_build_and_the_file_decoder() {
    let decoder = FileDecoder::new();
    let system = AudioToolboxDecoder::new().unwrap();
    assert!(system.id().starts_with("audiotoolbox-"), "{}", system.id());
    assert!(system.id().len() > "audiotoolbox-".len());
    assert_eq!(
        decoder.id(),
        format!("{}+{}", SymphoniaDecoder::ID, system.id())
    );
    assert_eq!(
        decoder.decoder_id_for(Path::new("a.M4A")),
        system.id(),
        "AAC goes to the system"
    );
    assert_eq!(
        decoder.decoder_id_for(Path::new("a.mp3")),
        SymphoniaDecoder::ID
    );
}

#[test]
fn the_table_routes_every_extension_once() {
    assert_eq!(route("m4a"), Some(Route::System));
    assert_eq!(route("MP4"), Some(Route::System));
    assert_eq!(route("aac"), Some(Route::System));
    assert_eq!(route("mp3"), Some(Route::Symphonia));
    assert_eq!(route("flac"), Some(Route::Symphonia));
    assert_eq!(route("m4p"), Some(Route::Protected));
    assert_eq!(route("txt"), None);
    let decoder = FileDecoder::new();
    assert!(decoder.handles_extension("m4a"));
    assert!(decoder.handles_extension("m4p"), "scanned, then refused");
    assert!(!SymphoniaDecoder.handles_extension("m4a"));
}

#[test]
fn tags_of_an_m4a_are_read() {
    // afconvert writes no tags: reading them succeeds and finds none.
    let tags = FileDecoder::new()
        .read_tags(&m4a("mp3_source_124.aac128.m4a"))
        .unwrap();
    assert!(tags.bpm.is_none() && tags.key.is_none());
}

/// Rewrites the first audio sample entry `from` into `to` (same length), as a protected file
/// carries it.
fn mark(bytes: &mut [u8], from: &[u8; 4], to: &[u8; 4]) {
    let stsd = bytes.windows(4).position(|w| w == b"stsd").unwrap();
    let at = stsd + bytes[stsd..].windows(4).position(|w| w == from).unwrap();
    bytes[at..at + 4].copy_from_slice(to);
}

#[test]
fn protected_files_are_refused_without_decoding() {
    let dir = tempfile::tempdir().unwrap();
    let decoder = FileDecoder::new();
    for (source, entry) in [
        ("mp3_source_124.aac128.m4a", b"mp4a"),
        ("mp3_source_124.alac.m4a", b"alac"),
    ] {
        let bytes = std::fs::read(m4a(source)).unwrap();
        for (to, ext) in [(b"drms", "m4a"), (b"enca", "mp4")] {
            let mut marked = bytes.clone();
            mark(&mut marked, entry, to);
            let p = dir.path().join(format!("protected.{ext}"));
            std::fs::write(&p, &marked).unwrap();
            let err = decoder.decode(&p).unwrap_err();
            assert!(
                matches!(err, DecodeError::Protected),
                "{source} {to:?}: {err}"
            );
            assert_eq!(err.to_string(), "protected by DRM; cannot be played");
            assert!(matches!(decoder.read_tags(&p), Err(DecodeError::Protected)));
        }
        // A `.m4p` is refused by its name, whatever it holds.
        let p = dir.path().join("store.m4p");
        std::fs::write(&p, &bytes).unwrap();
        assert!(matches!(decoder.decode(&p), Err(DecodeError::Protected)));
        // And the unmarked copy decodes.
        let p = dir.path().join("plain.m4a");
        std::fs::write(&p, &bytes).unwrap();
        assert_eq!(decoder.decode(&p).unwrap().frames(), SOURCE_FRAMES);
    }
}

#[test]
fn missing_and_foreign_files_fail_cleanly() {
    let decoder = FileDecoder::new();
    assert!(decoder.decode(&m4a("does-not-exist.m4a")).is_err());
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("text.m4a");
    std::fs::write(&p, b"not audio at all").unwrap();
    assert!(decoder.decode(&p).is_err());
}

fn pieces(d: &dyn Decoder, p: &Path) -> Vec<Vec<f32>> {
    let mut joined: Vec<Vec<f32>> = Vec::new();
    d.decode_pieces(p, &mut |_, piece| {
        if joined.is_empty() {
            joined = vec![Vec::new(); piece.len()];
        }
        for (d, s) in joined.iter_mut().zip(piece) {
            d.extend_from_slice(s);
        }
        Ok(())
    })
    .unwrap();
    joined
}

/// Calls `f` `pad` frames deeper on the stack.
#[inline(never)]
fn at_depth(pad: usize, f: &dyn Fn() -> Vec<Vec<f32>>) -> Vec<Vec<f32>> {
    if pad == 0 {
        return f();
    }
    let buf = [pad as u8; 16];
    let r = at_depth(pad - 1, f);
    std::hint::black_box(&buf);
    r
}

#[test]
fn samples_do_not_depend_on_who_asks() {
    // AudioToolbox's float results depended on the caller's stack (most samples differed in
    // their last bits every fourth call depth); the decoder runs on its own thread so they
    // cannot.
    let decoder = FileDecoder::new();
    for (name, ..) in FILES {
        let p = m4a(name);
        let reference = pieces(&decoder, &p);
        for pad in 0..8 {
            let other = at_depth(pad, &|| pieces(&decoder, &p));
            assert!(
                other == reference,
                "{name}: depth {pad} decodes differently"
            );
            let whole = at_depth(pad, &|| decoder.decode(&p).unwrap().channels);
            assert!(whole == reference, "{name}: depth {pad}, whole decode");
        }
    }
}
