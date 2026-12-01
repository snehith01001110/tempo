//! `dj soak` and `dj play --mock` end to end on a small fixture library.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use dj_fixtures::{WavFormat, catalog, render, write_fixture};

fn library(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let specs = catalog();
    for name in [
        "house_124_am",
        "house_48k_124",
        "drift_linear_122_126",
        "hiphop_85",
    ] {
        let spec = specs.iter().find(|s| s.name == name).unwrap();
        let path = write_fixture(dir, &render(spec), WavFormat::Pcm16).unwrap();
        let _ = std::fs::remove_file(path.with_extension("truth.json"));
    }
}

#[test]
fn soak_runs_clean_on_a_small_library() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("soak")
        .arg(&music)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--hours", "0.15", "--max-gap", "20"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("PASS"));
}

#[test]
fn play_takes_console_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let mut child = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("play")
        .arg(&music)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--mock", "--seconds", "6", "--first", "house_124"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "next drift").unwrap();
        writeln!(stdin, "soon nonexistent").unwrap();
        writeln!(stdin, "skip").unwrap();
        writeln!(stdin, "status").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("now playing house_124_am"));
    assert!(stdout.contains("ok: queued next"));
    assert!(stdout.contains("? no track matches"));
    assert!(stdout.contains("ok: skipping"));
    assert!(stdout.contains("xruns 0, resyncs 0"));
}
