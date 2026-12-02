use std::path::Path;

use dj_core::analysis::{AnalysisOutcome, MixCapability};
use dj_core::ids::Digest;

use super::*;

fn key(tracker: &str) -> CacheKeyParts {
    CacheKeyParts {
        analyzer_version: 1,
        config_fingerprint: Digest::of_bytes(b"config"),
        decoder: "symphonia-0.6.1".to_owned(),
        beat_tracker: tracker.to_owned(),
        key_detector: "chroma_kk:1".to_owned(),
    }
}

fn audio(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "mp3")
}

fn failed_outcome() -> AnalysisOutcome {
    AnalysisOutcome::Failed(dj_core::analysis::AnalysisFailure {
        reason: "test".to_owned(),
        attempts: 1,
        provenance: key("dsp:1").provenance(),
    })
}

#[test]
fn scan_hashes_only_new_or_changed_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub/b.mp3"), b"bbbb").unwrap();
    std::fs::write(dir.path().join("sub/copy-of-a.mp3"), b"aaaa").unwrap();
    std::fs::write(dir.path().join("notes.txt"), b"not audio").unwrap();
    std::fs::write(dir.path().join(".hidden.mp3"), b"hidden").unwrap();
    let mut lib = Library::in_memory().unwrap();
    let first = lib.scan(dir.path(), &audio).unwrap();
    assert_eq!(
        first,
        ScanReport {
            files: 3,
            hashed: 3,
            tracks: 2
        }
    );
    let before = lib.total_changes();
    let second = lib.scan(dir.path(), &audio).unwrap();
    assert_eq!(second.hashed, 0);
    assert_eq!(
        lib.total_changes(),
        before,
        "an unchanged re-scan writes nothing"
    );

    std::fs::write(dir.path().join("sub/b.mp3"), b"bbbb changed").unwrap();
    let third = lib.scan(dir.path(), &audio).unwrap();
    assert_eq!(third.hashed, 1);
    assert_eq!(third.tracks, 2, "a + its copy, and the changed b");
    assert_eq!(lib.tracks().unwrap().len(), 2, "the old b has no file left");
}

#[test]
fn stale_tracks_are_queued_once_and_requeued_when_the_key_changes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    std::fs::write(dir.path().join("b.mp3"), b"bbbb").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    assert_eq!(lib.enqueue_stale(&key("dsp:1"), dir.path()).unwrap(), 2);
    assert_eq!(lib.enqueue_stale(&key("dsp:1"), dir.path()).unwrap(), 0);

    // Finish both.
    while let Some(job) = lib.claim_job(1).unwrap() {
        lib.complete_job(&job, &failed_outcome()).unwrap();
    }
    assert_eq!(lib.job_counts().unwrap(), JobCounts::default());
    let before = lib.total_changes();
    assert_eq!(lib.enqueue_stale(&key("dsp:1"), dir.path()).unwrap(), 0);
    assert_eq!(lib.total_changes(), before, "nothing stale: no writes");

    // A different beat tracker makes every analysis stale.
    assert_eq!(
        lib.enqueue_stale(&key("beat_this_full:5f810deb"), dir.path())
            .unwrap(),
        2
    );
}

#[test]
fn failures_retry_then_become_permanent_and_playable() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("bad.mp3"), b"not really audio").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    let k = key("dsp:1");
    lib.enqueue_stale(&k, dir.path()).unwrap();
    for attempt in 1..=3 {
        let job = lib.claim_job(7).unwrap().expect("job");
        assert_eq!(job.attempts, attempt);
        let permanent = lib.fail_job(&job, "corrupt", 3, &k).unwrap();
        assert_eq!(permanent, attempt == 3);
    }
    assert!(lib.claim_job(7).unwrap().is_none());
    assert_eq!(lib.job_counts().unwrap().failed, 1);
    let rows = lib.tracks().unwrap();
    match &rows[0].outcome {
        Some(AnalysisOutcome::Failed(f)) => {
            assert_eq!(f.attempts, 3);
            assert_eq!(f.reason, "corrupt");
        }
        other => panic!("expected a stored failure, got {other:?}"),
    }
    // A permanent failure under the same key is not retried on the next run.
    assert_eq!(lib.enqueue_stale(&k, dir.path()).unwrap(), 0);
    // The planner treats it as PlainCrossfadeOnly (capability is derived, not stored).
    let _ = MixCapability::PlainCrossfadeOnly;
}

#[test]
fn jobs_of_dead_workers_are_recovered() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    let k = key("dsp:1");
    lib.enqueue_stale(&k, dir.path()).unwrap();
    let job = lib.claim_job(42).unwrap().unwrap();
    assert_eq!(lib.job_counts().unwrap().running, 1);
    // Worker 42 is still alive: nothing happens.
    assert_eq!(lib.recover_orphans(&[42], 3, &k).unwrap(), 0);
    // Worker 42 died.
    assert_eq!(lib.recover_orphans(&[], 3, &k).unwrap(), 1);
    let again = lib.claim_job(43).unwrap().unwrap();
    assert_eq!(again.track_id, job.track_id);
    assert_eq!(again.attempts, 2);
}

#[test]
fn library_persists_across_opens() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    let db = dir.path().join("state/library.sqlite");
    {
        let mut lib = Library::open(&db).unwrap();
        lib.scan(dir.path(), &audio).unwrap();
    }
    let mut lib = Library::open(&db).unwrap();
    assert_eq!(lib.scan(dir.path(), &audio).unwrap().hashed, 0);
    assert_eq!(lib.tracks().unwrap().len(), 1);
}

#[test]
fn a_moved_folder_keeps_its_analyses_and_is_found_at_its_new_place() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old");
    std::fs::create_dir(&old).unwrap();
    std::fs::write(old.join("a.mp3"), b"aaaa").unwrap();
    std::fs::write(old.join("b.mp3"), b"bbbb").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(&old, &audio).unwrap();
    assert_eq!(lib.tracks_under(&old).unwrap().len(), 2);

    // The folder moves; its files are the same songs.
    let new = dir.path().join("music").join("moved");
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    std::fs::rename(&old, &new).unwrap();
    let report = lib.scan(&new, &audio).unwrap();
    assert_eq!(report.tracks, 2);
    let rows = lib.tracks_under(&new).unwrap();
    assert_eq!(rows.len(), 2, "found at the new place");
    assert!(rows.iter().all(|r| r.path.starts_with(&new)), "{rows:?}");

    // Scanning the old place forgets the files that are gone; the tracks stay.
    std::fs::create_dir(&old).unwrap();
    lib.scan(&old, &audio).unwrap();
    assert!(lib.tracks_under(&old).unwrap().is_empty());
    assert_eq!(lib.tracks().unwrap().len(), 2);
    assert!(
        lib.tracks()
            .unwrap()
            .iter()
            .all(|r| r.path.starts_with(&new))
    );
}

#[test]
fn only_the_chosen_folders_tracks_are_queued_from_their_files_there() {
    let base = tempfile::tempdir().unwrap();
    let old = base.path().join("old");
    let music = base.path().join("Music");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::create_dir_all(&music).unwrap();
    // The same song in an old folder (scanned once, since moved away) and in Music, plus a
    // song only the old folder had.
    std::fs::write(old.join("a.mp3"), b"aaaa").unwrap();
    std::fs::write(old.join("gone.mp3"), b"gggg").unwrap();
    std::fs::write(music.join("a.mp3"), b"aaaa").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(&old, &audio).unwrap();
    lib.enqueue_stale(&key("dsp:1"), &old).unwrap();
    std::fs::remove_dir_all(&old).unwrap();
    lib.scan(&music, &audio).unwrap();
    // Only Music's song, from its file in Music; the old folder's queued jobs are dropped.
    assert_eq!(lib.enqueue_stale(&key("dsp:1"), &music).unwrap(), 1);
    let job = lib.claim_job(1).unwrap().expect("a job");
    assert!(job.path.starts_with(&music), "{}", job.path.display());
    assert!(lib.claim_job(1).unwrap().is_none());
}

#[test]
fn model_outputs_are_kept_per_track_and_model() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    let id = lib.tracks().unwrap()[0].track_id;
    assert_eq!(lib.model_output(id, "m:1").unwrap(), None);
    lib.store_model_output(id, "m:1", "[1]").unwrap();
    lib.store_model_output(id, "m:1", "[2]").unwrap();
    assert_eq!(lib.model_output(id, "m:1").unwrap().as_deref(), Some("[2]"));
    assert_eq!(lib.model_output(id, "m:2").unwrap(), None);
}

#[test]
fn waveforms_are_kept_per_track_and_key() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    let id = lib.tracks().unwrap()[0].track_id;
    assert_eq!(lib.waveform(id, "v1").unwrap(), None);
    lib.store_waveform(id, "v1", &[1, 2]).unwrap();
    lib.store_waveform(id, "v1", &[3]).unwrap();
    assert_eq!(lib.waveform(id, "v1").unwrap(), Some(vec![3]));
    assert_eq!(lib.waveform(id, "v2").unwrap(), None);
}
