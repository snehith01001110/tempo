//! Loading a track without copies (M10 PF-04): the memory a process needs at its peak while a
//! four-minute file is decoded and converted to the engine rate stays within 1.3 times the
//! loaded track's size (it was about 3.8 times: the whole decode, copies of it and the
//! resampler's output), measured as the peak resident memory of a process that does nothing
//! else.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::{Path, PathBuf};
use std::process::Command;

use dj_analysis::decode::SymphoniaDecoder;
use dj_engine::TrackBuffer;
use dj_fixtures::WavFormat;

/// The file [`load_only`] loads, when this test binary runs itself.
const FILE_VAR: &str = "DJ_TEST_LOAD_FILE";

/// Run by [`a_four_minute_track_loads_within_a_third_over_its_size`] in a process of its own:
/// loads the file named by `DJ_TEST_LOAD_FILE` (nothing without it) and prints its size.
#[test]
#[ignore = "run by the memory test in its own process"]
fn load_only() {
    let Some(file) = std::env::var_os(FILE_VAR) else {
        return;
    };
    let track = if file.is_empty() {
        None
    } else {
        Some(TrackBuffer::load(&SymphoniaDecoder, Path::new(&file), 48_000).unwrap())
    };
    let bytes = track.map_or(0, |t| 2 * t.frames() * std::mem::size_of::<f32>());
    println!("loaded-bytes {bytes}");
}

/// Runs [`load_only`] on `file` (empty: nothing) under `/usr/bin/time -l`; returns (the
/// process's peak resident memory, the track's size), bytes.
fn peak_of(file: &str) -> Option<(f64, f64)> {
    let exe = std::env::current_exe().ok()?;
    let out = Command::new("/usr/bin/time")
        .arg("-l")
        .arg(exe)
        .args([
            "--exact",
            "load_only",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(FILE_VAR, file)
        .output()
        .ok()?;
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    let number = |key: &str| -> Option<f64> {
        text.lines()
            .find(|l| l.contains(key))?
            .split_whitespace()
            .find_map(|w| w.parse::<f64>().ok())
    };
    Some((
        number("maximum resident set size")?,
        number("loaded-bytes")?,
    ))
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

#[test]
fn a_four_minute_track_loads_within_a_third_over_its_size() {
    let tmp = tempfile::tempdir().unwrap();
    let spec = dj_fixtures::songs().remove(0).at_length(240.0);
    let rendered = dj_fixtures::render(&spec);
    let wav = dj_fixtures::write_fixture(tmp.path(), &rendered, WavFormat::Pcm16).unwrap();
    drop(rendered);
    let mut files = vec![("wav 44.1 kHz", wav.clone())];
    for (label, name, args) in [
        ("flac", "song.flac", &["-f", "flac", "-d", "flac"][..]),
        (
            "aac",
            "song.m4a",
            &["-f", "m4af", "-d", "aac", "-b", "192000"][..],
        ),
    ] {
        if let Some(f) = afconvert(&wav, tmp.path().join(name), args) {
            files.push((label, f));
        }
    }
    files.push((
        "mp3",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mp3/mp3_source_124.vbr4.mp3"),
    ));
    let Some((empty, _)) = peak_of("") else {
        println!("skipped: /usr/bin/time is not available");
        return;
    };
    for (label, file) in files {
        let (peak, size) = peak_of(file.to_str().unwrap()).unwrap();
        let ratio = (peak - empty) / size;
        println!(
            "{label:>12}: {:.1} MB loaded, the process grew {:.1} MB at its peak ({ratio:.2} times)",
            size / 1e6,
            (peak - empty) / 1e6
        );
        assert!(ratio <= 1.3, "{label}: peak {ratio:.2} times the track");
    }
}
