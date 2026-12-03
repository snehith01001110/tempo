//! `dj analyze` end to end: worker processes, the library, and re-runs being no-ops.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use dj_core::analysis::AnalysisOutcome;
use dj_fixtures::{WavFormat, find, render, write_fixture};
use dj_library::Library;

fn dj() -> Command {
    Command::new(env!("CARGO_BIN_EXE_dj"))
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn music_dir(root: &Path) -> PathBuf {
    let dir = root.join("music");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let r = render(&find("key_08a_am").unwrap());
    write_fixture(&dir, &r, WavFormat::Pcm16).unwrap();
    std::fs::remove_file(dir.join("key_08a_am.truth.json")).unwrap();
    std::fs::copy(
        repo().join("fixtures/mp3/mp3_source_124.cbr128.mp3"),
        dir.join("sub/source.mp3"),
    )
    .unwrap();
    std::fs::write(dir.join("broken.mp3"), b"this is not audio").unwrap();
    std::fs::write(dir.join("notes.txt"), b"ignored").unwrap();
    dir
}

fn analyze(dir: &Path, db: &Path, models: &Path) -> String {
    let out = dj()
        .args(["analyze"])
        .arg(dir)
        .arg("--db")
        .arg(db)
        .arg("--models")
        .arg(models)
        .args(["--workers", "2"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "dj analyze failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

#[test]
fn analyze_fills_the_library_and_reruns_are_noops() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = music_dir(tmp.path());
    let db = tmp.path().join("library.sqlite");
    let no_models = tmp.path().join("no-models");

    let first = analyze(&dir, &db, &no_models);
    assert!(
        first.contains("3 audio files, 3 tracks (3 newly hashed); 3 to analyze with dsp:1"),
        "{first}"
    );

    let lib = Library::open(&db).unwrap();
    let rows = lib.tracks().unwrap();
    assert_eq!(rows.len(), 3);
    let complete = rows
        .iter()
        .filter(|r| matches!(r.outcome, Some(AnalysisOutcome::Complete(_))))
        .count();
    let failed: Vec<_> = rows
        .iter()
        .filter(|r| matches!(r.outcome, Some(AnalysisOutcome::Failed(_))))
        .collect();
    assert_eq!(complete, 2);
    assert_eq!(failed.len(), 1);
    assert!(failed[0].path.ends_with("broken.mp3"));
    let times = lib.analysis_times().unwrap();
    drop(lib);

    // Second run: nothing hashed, nothing queued, nothing rewritten.
    let second = analyze(&dir, &db, &no_models);
    assert!(
        second.contains("(0 newly hashed); 0 to analyze"),
        "{second}"
    );
    let lib = Library::open(&db).unwrap();
    assert_eq!(lib.analysis_times().unwrap(), times);

    // Tags were read as hints.
    let mp3 = lib
        .tracks()
        .unwrap()
        .into_iter()
        .find(|r| r.path.ends_with("source.mp3"))
        .unwrap();
    match mp3.outcome {
        Some(AnalysisOutcome::Complete(a)) => {
            assert_eq!(a.tags.bpm.unwrap().raw, "124");
            assert!(a.grid.is_some());
        }
        other => panic!("expected an analysis, got {other:?}"),
    }
}

#[test]
fn a_different_beat_tracker_reanalyzes() {
    let models = repo().join("models");
    if !models.join("beat_this_small.onnx").exists() {
        eprintln!("skipping: no model files");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("music");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        repo().join("fixtures/mp3/mp3_source_124.vbr4.mp3"),
        dir.join("a.mp3"),
    )
    .unwrap();
    let db = tmp.path().join("library.sqlite");
    let first = analyze(&dir, &db, &tmp.path().join("none"));
    assert!(first.contains("1 to analyze with dsp:1"), "{first}");
    let second = analyze(&dir, &db, &models);
    assert!(second.contains("1 to analyze with beat_this_"), "{second}");
    let third = analyze(&dir, &db, &models);
    assert!(third.contains("0 to analyze"), "{third}");
}

/// GW-06: one analysis per library. While another process holds the library's analysis lock,
/// `dj analyze` stops with a message naming it instead of queueing that process's jobs again;
/// once the lock is free it runs.
#[test]
fn a_second_analysis_of_the_same_library_stops_with_a_clear_message() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = music_dir(tmp.path());
    let db = tmp.path().join("library.sqlite");
    let no_models = tmp.path().join("no-models");
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(tmp.path().join("library.sqlite.analysis.lock"))
        .unwrap();
    lock.lock().unwrap();
    std::fs::write(tmp.path().join("library.sqlite.analysis.lock"), "4242").unwrap();
    let out = dj()
        .args(["analyze"])
        .arg(&dir)
        .arg("--db")
        .arg(&db)
        .arg("--models")
        .arg(&no_models)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("another dj process (pid 4242) is analysing the library"),
        "{stderr}"
    );
    let lib = Library::open(&db).unwrap();
    assert_eq!(lib.job_counts().unwrap().queued, 0, "nothing was queued");
    drop(lib);
    lock.unlock().unwrap();
    let stdout = analyze(&dir, &db, &no_models);
    assert!(stdout.contains("library:"), "{stdout}");
}
