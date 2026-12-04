//! Decoding a window of a track (M10 PF-04): `[start, end)` at the engine rate, decoded from
//! near `start` only, must be sample for sample the same span of the whole track as the engine
//! loads it, in every supported file format, through the decoder playback uses. MP3 seeks
//! between packets that carry state, so symphonia starts early and discards; this proves it is
//! enough. AAC and ALAC go to the system's decoder (ADR 0039), which decodes from the start
//! and discards up to the window.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::{Path, PathBuf};
use std::process::Command;

use dj_analysis::decode::file_decoder;
use dj_core::decode::Decoder;
use dj_engine::TrackBuffer;
use dj_fixtures::{FixtureSpec, WavFormat};

const SR: u32 = 48_000;

/// Checks windows at the start, inside, across the end and past the end of `file`.
fn check(label: &str, file: &Path) {
    let whole = TrackBuffer::load(file_decoder(), file, SR).unwrap();
    // The streamed load is the whole decode, converted.
    let decoded = file_decoder().decode(file).unwrap();
    let reference = TrackBuffer::from_decoded(&decoded, SR).unwrap();
    assert!(whole == reference, "{label}: the streamed load differs");
    let n = whole.frames() as u64;
    let s = u64::from(SR);
    let windows = [
        (0, s),
        (1, 2),
        (3 * s + 1_234, 7 * s + 99),
        (n / 2, n / 2 + 5 * s),
        (n / 2 + 1, n / 2 + 2),
        (n - 3 * s, n),
        (n - 2 * s, n + s),
        (n + 10, n + 20),
    ];
    for (start, end) in windows {
        let w = TrackBuffer::load_window(file_decoder(), file, SR, start, end).unwrap();
        let (a, b) = (start.min(n) as usize, end.min(n) as usize);
        assert_eq!(w.frames(), b - a, "{label} [{start}, {end}): length");
        let differ = w
            .left
            .iter()
            .zip(&whole.left[a..b])
            .chain(w.right.iter().zip(&whole.right[a..b]))
            .filter(|(x, y)| x.to_bits() != y.to_bits())
            .count();
        assert_eq!(
            differ, 0,
            "{label} [{start}, {end}): {differ} samples differ"
        );
    }
    println!(
        "{label:>14}: {} Hz {}, {:.1} s, {} windows equal",
        decoded.sample_rate_hz,
        decoded.codec,
        n as f64 / f64::from(SR),
        windows.len()
    );
}

fn afconvert(wav: &Path, out: PathBuf, args: &[&str]) -> Option<PathBuf> {
    let ok = Command::new("afconvert")
        .args(args)
        .arg(wav)
        .arg(&out)
        .status()
        .is_ok_and(|s| s.success());
    ok.then_some(out)
}

fn wav(dir: &Path, spec: &FixtureSpec) -> PathBuf {
    let rendered = dj_fixtures::render(spec);
    dj_fixtures::write_fixture(dir, &rendered, WavFormat::Pcm16).unwrap()
}

#[test]
fn a_window_decodes_as_the_same_span_of_the_whole_track_in_every_format() {
    let tmp = tempfile::tempdir().unwrap();
    let spec = dj_fixtures::songs().remove(0).at_length(40.0);
    let at_44k = wav(tmp.path(), &spec);
    check("wav 44.1 kHz", &at_44k);
    let dir48 = tmp.path().join("48k");
    std::fs::create_dir_all(&dir48).unwrap();
    let at_48k = wav(
        &dir48,
        &FixtureSpec {
            sample_rate_hz: SR,
            ..spec.clone()
        },
    );
    check("wav 48 kHz", &at_48k);

    // The committed MP3s: constant and variable bit rate, with and without the LAME tag
    // that carries the gapless delay.
    let mp3 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mp3");
    for name in [
        "mp3_source_124.cbr128.mp3",
        "mp3_source_124.vbr4.mp3",
        "mp3_source_124.cbr128.nolametag.mp3",
    ] {
        check(name, &mp3.join(name));
    }

    // The committed MP4s (AAC-LC, HE-AAC, ALAC), where the system's decoder exists.
    if dj_analysis::decode::AudioToolboxDecoder::new().is_some() {
        let m4a = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/m4a");
        for name in [
            "mp3_source_124.aac128.m4a",
            "mp3_source_124.heaac48.m4a",
            "mp3_source_124.alac.m4a",
        ] {
            check(name, &m4a.join(name));
        }
    }

    // What macOS can write: FLAC, AIFF, AAC and ALAC in MP4. Skipped where afconvert is not
    // installed (it is on every Mac, CI's included). Ogg Vorbis has no encoder on the runner
    // (as in the stem store's test); it falls under the decoder's general rule.
    for (label, name, args, source) in [
        (
            "flac",
            "song.flac",
            &["-f", "flac", "-d", "flac"][..],
            &at_44k,
        ),
        (
            "aiff",
            "song.aiff",
            &["-f", "AIFF", "-d", "BEI16"][..],
            &at_44k,
        ),
        (
            "aac",
            "song.m4a",
            &["-f", "m4af", "-d", "aac", "-b", "192000"][..],
            &at_44k,
        ),
        (
            "aac 48 kHz",
            "song48.m4a",
            &["-f", "m4af", "-d", "aac", "-b", "192000"][..],
            &at_48k,
        ),
        (
            "alac",
            "song-alac.m4a",
            &["-f", "m4af", "-d", "alac"][..],
            &at_44k,
        ),
    ] {
        match afconvert(source, tmp.path().join(name), args) {
            Some(file) => check(label, &file),
            None => println!("{label:>14}: skipped (no afconvert)"),
        }
    }
}
