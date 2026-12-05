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

/// RL-01: AAC, HE-AAC and ALAC through the system decoder; a protected file is listed with a
/// plain reason, failed for good at once, and never offered for playing.
#[cfg(target_os = "macos")]
#[test]
fn m4a_files_analyze_and_a_protected_one_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("music");
    std::fs::create_dir_all(&dir).unwrap();
    let m4a = repo().join("fixtures/m4a");
    for name in [
        "mp3_source_124.aac128.m4a",
        "mp3_source_124.heaac48.m4a",
        "mp3_source_124.alac.m4a",
    ] {
        std::fs::copy(m4a.join(name), dir.join(name)).unwrap();
    }
    // The same audio, its sample entry marked as FairPlay's, as a store-bought protected file
    // carries it.
    let mut bytes = std::fs::read(m4a.join("mp3_source_124.aac128.m4a")).unwrap();
    let stsd = bytes.windows(4).position(|w| w == b"stsd").unwrap();
    let at = stsd + bytes[stsd..].windows(4).position(|w| w == b"mp4a").unwrap();
    bytes[at..at + 4].copy_from_slice(b"drms");
    std::fs::write(dir.join("bought.m4a"), &bytes).unwrap();
    let db = tmp.path().join("library.sqlite");
    let out = analyze(&dir, &db, &tmp.path().join("no-models"));
    assert!(out.contains("4 audio files, 4 tracks"), "{out}");
    let lib = Library::open(&db).unwrap();
    for row in lib.tracks().unwrap() {
        let name = row.path.file_name().unwrap().to_string_lossy().into_owned();
        match (&row.outcome, name.as_str()) {
            (Some(AnalysisOutcome::Failed(f)), "bought.m4a") => {
                assert_eq!(f.reason, "protected by DRM; cannot be played");
                assert_eq!(f.attempts, 1, "never retried");
            }
            (Some(AnalysisOutcome::Complete(a)), n) if n != "bought.m4a" => {
                assert!(a.grid.is_some(), "{n}");
                assert!(a.provenance.decoder.contains("+audiotoolbox-"), "{n}");
            }
            (other, n) => panic!("{n}: {other:?}"),
        }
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

#[test]
fn workers_leave_before_their_next_track_when_the_process_that_started_them_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("music");
    std::fs::create_dir_all(&dir).unwrap();
    let songs = dj_fixtures::songs();
    let total = songs.len().min(12);
    for spec in songs.iter().take(total) {
        let r = render(spec);
        write_fixture(&dir, &r, WavFormat::Pcm16).unwrap();
        std::fs::remove_file(dir.join(format!("{}.truth.json", spec.name))).unwrap();
    }
    let db = tmp.path().join("library.sqlite");
    let mut supervisor = dj()
        .args(["analyze"])
        .arg(&dir)
        .arg("--db")
        .arg(&db)
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--workers", "1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let analysed = || {
        Library::open(&db)
            .ok()
            .and_then(|l| l.outcome_counts().ok())
            .map_or(0, |c| c.complete)
    };
    let started = std::time::Instant::now();
    while analysed() == 0 {
        assert!(started.elapsed().as_secs() < 300, "nothing was analysed");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // The supervisor dies (as `dj serve` killed mid-analysis would).
    let seen = analysed();
    supervisor.kill().unwrap();
    supervisor.wait().unwrap();
    let workers = || {
        let out = Command::new("pgrep")
            .arg("-f")
            .arg(format!("analyze-worker --db {}", db.display()))
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).lines().count()
    };
    let killed = std::time::Instant::now();
    while workers() > 0 {
        assert!(
            killed.elapsed().as_secs() < 120,
            "a worker outlived its supervisor"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // It finished the track it was on, at most, and left the rest queued.
    let done = analysed();
    let lib = Library::open(&db).unwrap();
    let counts = lib.job_counts().unwrap();
    println!(
        "{done} of {total} analysed when the worker left; {} queued",
        counts.queued
    );
    assert!(done <= seen + 2 && done < total, "{done} (seen {seen})");
    assert_eq!(counts.running, 0);
}

/// A folder of `n` fixture songs, and a home for `dj`, under the build's `target/` (ADR 0055's
/// tests).
fn fixture_songs(n: usize) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = tmp.path().join("music");
    std::fs::create_dir_all(&dir).unwrap();
    for spec in dj_fixtures::songs().iter().take(n) {
        let r = render(spec);
        write_fixture(&dir, &r, WavFormat::Pcm16).unwrap();
        std::fs::remove_file(dir.join(format!("{}.truth.json", spec.name))).unwrap();
    }
    (tmp, dir)
}

/// `dj analyze` on `dir` with `workers` workers, started in the background.
fn start_analysis(tmp: &Path, dir: &Path, db: &Path, workers: usize) -> std::process::Child {
    dj().args(["analyze"])
        .arg(dir)
        .arg("--db")
        .arg(db)
        .arg("--models")
        .arg(tmp.join("no-models"))
        .args(["--workers", &workers.to_string()])
        .env("DJ_HOME", tmp.join("home"))
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

/// The pids of the analysis workers on `db`.
fn worker_pids(db: &Path) -> Vec<String> {
    let out = Command::new("pgrep")
        .arg("-f")
        .arg(format!("analyze-worker --db {}", db.display()))
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Waits until `n` jobs are running on `db`.
fn wait_running(db: &Path, n: usize) {
    let started = std::time::Instant::now();
    loop {
        let running = Library::open(db)
            .ok()
            .and_then(|l| l.job_counts().ok())
            .map_or(0, |c| c.running);
        if running >= n {
            return;
        }
        assert!(started.elapsed().as_secs() < 300, "no analysis started");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn signal(pid: &str, signal: &str) {
    assert!(
        Command::new("kill")
            .args([signal, pid])
            .status()
            .unwrap()
            .success()
    );
}

/// Waits up to `secs` for no analysis worker on `db` to be left; panics otherwise.
fn assert_workers_gone_within(db: &Path, secs: f64, what: &str) -> f64 {
    let started = std::time::Instant::now();
    loop {
        let left = worker_pids(db);
        if left.is_empty() {
            return started.elapsed().as_secs_f64();
        }
        if started.elapsed().as_secs_f64() > secs {
            for pid in &left {
                let _ = Command::new("kill").args(["-KILL", pid]).status();
            }
            panic!("{} worker(s) outlived {what} by {secs} s", left.len());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn workers_end_within_seconds_when_their_parent_is_killed_mid_track_even_stopped_ones() {
    let (tmp, dir) = fixture_songs(6);
    let db = tmp.path().join("library.sqlite");
    let mut parent = start_analysis(tmp.path(), &dir, &db, 3);
    wait_running(&db, 3);
    let pids = worker_pids(&db);
    assert_eq!(pids.len(), 3, "{pids:?}");
    // One worker stopped, as the scheduler stops them while a heavier job runs (PF-07).
    signal(&pids[0], "-STOP");
    parent.kill().unwrap(); // SIGKILL: no shutdown of its own
    parent.wait().unwrap();
    let took = assert_workers_gone_within(&db, 5.0, "a parent killed with SIGKILL");
    println!("workers gone {took:.2} s after their parent was killed");
    // The tracks they were on are back in the queue, their attempts not counted.
    let mut lib = Library::open(&db).unwrap();
    let counts = lib.job_counts().unwrap();
    assert_eq!(counts.running, 0);
    assert!(counts.queued >= 3, "{counts:?}");
    while let Some(job) = lib.claim_job(99).unwrap() {
        assert_eq!(job.attempts, 1, "{}", job.path.display());
    }
}

#[test]
fn a_worker_sent_sigterm_ends_cleanly_and_its_track_is_analysed_by_the_next() {
    let (tmp, dir) = fixture_songs(3);
    let db = tmp.path().join("library.sqlite");
    // Started by a process that ignores SIGTERM, as the engine did once the app had gone: an
    // ignored signal is inherited, and workers once ignored the SIGTERM that should end them.
    let mut parent = Command::new("sh")
        .arg("-c")
        .arg("trap '' TERM; exec \"$0\" \"$@\"")
        .arg(env!("CARGO_BIN_EXE_dj"))
        .arg("analyze")
        .arg(&dir)
        .arg("--db")
        .arg(&db)
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--workers", "1"])
        .env("DJ_HOME", tmp.path().join("home"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    wait_running(&db, 1);
    let pids = worker_pids(&db);
    assert_eq!(pids.len(), 1, "{pids:?}");
    signal(&pids[0], "-TERM");
    let started = std::time::Instant::now();
    while worker_pids(&db).contains(&pids[0]) {
        if started.elapsed().as_secs_f64() > 2.0 {
            let _ = parent.kill();
            signal(&pids[0], "-KILL");
            panic!("a worker ignored SIGTERM");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // It left cleanly (no crash for the run to count) and the run went on with a new worker:
    // every track analysed, none failed.
    let out = parent.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("exited with"), "{stderr}");
    let lib = Library::open(&db).unwrap();
    let outcomes = lib.outcome_counts().unwrap();
    assert_eq!((outcomes.complete, outcomes.failed), (3, 0));
}
