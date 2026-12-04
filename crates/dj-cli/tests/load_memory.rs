//! Loading a track without copies (M10 PF-04): the memory a process needs at its peak while a
//! four-minute file is decoded and converted to the engine rate stays within 1.3 times the
//! loaded track's size (it was about 3.8 times: the whole decode, copies of it and the
//! resampler's output), measured as the peak resident memory of a process that does nothing
//! else, over the same process loading a few seconds of the same format first. The warm-up
//! takes out what a decoder costs once per process: the system's AAC decoder holds 16 MB of
//! its own from its first file on (about 200,000 small allocations, the same after one second
//! of audio as after four minutes), and whether its pages are counted varied from run to run
//! (1.11 to 1.58 times without the warm-up).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::{Path, PathBuf};
use std::process::Command;

use dj_analysis::decode::file_decoder;
use dj_engine::TrackBuffer;
use dj_fixtures::WavFormat;

/// The file [`load_only`] loads, when this test binary runs itself.
const FILE_VAR: &str = "DJ_TEST_LOAD_FILE";
/// A short file [`load_only`] loads and drops first (none when empty).
const WARM_VAR: &str = "DJ_TEST_WARM_FILE";

/// Run by [`a_four_minute_track_loads_within_a_third_over_its_size`] in a process of its own:
/// loads and drops the file named by `DJ_TEST_WARM_FILE` (if any), then loads the file named
/// by `DJ_TEST_LOAD_FILE` (nothing without it or when empty) and prints its size.
#[test]
#[ignore = "run by the memory test in its own process"]
fn load_only() {
    let Some(file) = std::env::var_os(FILE_VAR) else {
        return;
    };
    if let Some(warm) = std::env::var_os(WARM_VAR).filter(|w| !w.is_empty()) {
        drop(TrackBuffer::load(file_decoder(), Path::new(&warm), 48_000).unwrap());
    }
    let track = if file.is_empty() {
        None
    } else {
        Some(TrackBuffer::load(file_decoder(), Path::new(&file), 48_000).unwrap())
    };
    let bytes = track.map_or(0, |t| 2 * t.frames() * std::mem::size_of::<f32>());
    println!("loaded-bytes {bytes}");
}

/// Runs [`load_only`] on `file` (empty: nothing) after `warm` (empty: nothing) under
/// `/usr/bin/time -l`; returns (the process's peak resident memory, the track's size), bytes.
fn peak_of(warm: &str, file: &str) -> Option<(f64, f64)> {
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
        .env(WARM_VAR, warm)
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
    let mut rendered = dj_fixtures::render(&spec);
    let (long_dir, short_dir) = (tmp.path().join("long"), tmp.path().join("short"));
    std::fs::create_dir_all(&long_dir).unwrap();
    std::fs::create_dir_all(&short_dir).unwrap();
    let wav = dj_fixtures::write_fixture(&long_dir, &rendered, WavFormat::Pcm16).unwrap();
    // Its first two seconds.
    let two = 2 * spec.sample_rate_hz as usize;
    rendered.left.truncate(two);
    rendered.right.truncate(two);
    let short_wav = dj_fixtures::write_fixture(&short_dir, &rendered, WavFormat::Pcm16).unwrap();
    drop(rendered);
    // (label, the four-minute file, a few seconds of the same format to warm up with)
    let mut files = vec![("wav 44.1 kHz", wav.clone(), short_wav.clone())];
    for (label, ext, args) in [
        ("flac", "flac", &["-f", "flac", "-d", "flac"][..]),
        (
            "aac",
            "m4a",
            &["-f", "m4af", "-d", "aac", "-b", "192000"][..],
        ),
    ] {
        let long = afconvert(&wav, tmp.path().join(format!("song.{ext}")), args);
        let short = afconvert(&short_wav, tmp.path().join(format!("short.{ext}")), args);
        if let (Some(long), Some(short)) = (long, short) {
            files.push((label, long, short));
        }
    }
    // No short MP3 is committed; symphonia's MP3 decoder holds nothing of its own.
    files.push((
        "mp3",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mp3/mp3_source_124.vbr4.mp3"),
        PathBuf::new(),
    ));
    if peak_of("", "").is_none() {
        println!("skipped: /usr/bin/time is not available");
        return;
    }
    for (label, file, warm) in files {
        let warm = warm.to_str().unwrap();
        let (base, _) = peak_of(warm, "").unwrap();
        let (peak, size) = peak_of(warm, file.to_str().unwrap()).unwrap();
        let ratio = (peak - base) / size;
        println!(
            "{label:>12}: {:.1} MB loaded, the process grew {:.1} MB at its peak ({ratio:.2} times; \
             {:.1} MB after the warm-up)",
            size / 1e6,
            (peak - base) / 1e6,
            base / 1e6
        );
        assert!(ratio <= 1.3, "{label}: peak {ratio:.2} times the track");
    }
}
