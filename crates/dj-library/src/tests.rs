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
    assert_eq!(
        lib.outcome_counts().unwrap(),
        OutcomeCounts {
            complete: 0,
            failed: 2
        },
        "counted in the database as reading every analysis would"
    );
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
fn a_worker_asked_to_end_puts_its_job_back_without_counting_the_attempt() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    lib.enqueue_stale(&key("dsp:1"), dir.path()).unwrap();
    let job = lib.claim_job(1).unwrap().unwrap();
    // Another worker's id, or a job no longer running, is left alone.
    assert!(!lib.release_job(job.track_id, 2).unwrap());
    assert!(lib.release_job(job.track_id, 1).unwrap());
    assert!(!lib.release_job(job.track_id, 1).unwrap());
    let counts = lib.job_counts().unwrap();
    assert_eq!((counts.queued, counts.running), (1, 0));
    assert_eq!(lib.claim_job(1).unwrap().unwrap().attempts, 1);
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

#[test]
fn system_activity_is_kept_per_track_and_source() {
    use dj_core::stems::{ActivityFrames, Stem};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    let id = lib.tracks().unwrap()[0].track_id;
    let frames = ActivityFrames {
        source: "sys:1".to_owned(),
        os_build: "26A434".to_owned(),
        hop_s: 0.05,
        frames: vec![(Stem::Vocals, vec![0, 128, 255])],
        ranges: vec![(Stem::Vocals, vec![(0.05, 0.15)])],
    };
    assert_eq!(lib.system_activity(id, "sys:1").unwrap(), None);
    assert!(!lib.has_system_activity(id, "sys:1").unwrap());
    lib.store_system_activity(id, &frames).unwrap();
    assert_eq!(lib.system_activity(id, "sys:1").unwrap(), Some(frames));
    assert!(lib.has_system_activity(id, "sys:1").unwrap());
    assert_eq!(lib.system_activity(id, "sys:2").unwrap(), None);
    assert_eq!(
        lib.system_activity_tracks("sys:1").unwrap(),
        [id].into_iter().collect()
    );
    assert!(lib.system_activity_tracks("sys:2").unwrap().is_empty());
}

#[test]
fn stem_layers_are_kept_per_track_and_separator_and_version() {
    use dj_core::stems::{STEM_LAYER_VERSION, Stem, StemLayer};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    let id = lib.tracks().unwrap()[0].track_id;
    let layer = StemLayer {
        separator: "sep:1".to_owned(),
        version: STEM_LAYER_VERSION,
        beats: dj_core::stems::beats_digest(&[0.0, 0.5]),
        beat_lufs: vec![(Stem::Vocals, vec![-20.0, -70.0])],
        body_lufs: vec![(Stem::Vocals, -20.0)],
        beat_share: vec![(Stem::Vocals, vec![1.0, 0.0])],
        vocal_notes: vec![[0; 12]; 2],
        music_notes: vec![[0; 12]; 2],
    };
    assert_eq!(lib.stem_layer(id, "sep:1").unwrap(), None);
    lib.store_stem_layer(id, &layer).unwrap();
    assert_eq!(lib.stem_layer(id, "sep:1").unwrap(), Some(layer.clone()));
    assert_eq!(lib.stem_layer(id, "sep:2").unwrap(), None);
    assert!(lib.stem_layer_tracks("sep:1").unwrap().contains(&id));
    // A layer of another version is computed again, not read.
    let old = StemLayer {
        version: STEM_LAYER_VERSION + 1,
        ..layer
    };
    lib.store_stem_layer(id, &old).unwrap();
    assert_eq!(lib.stem_layer(id, "sep:1").unwrap(), None);
    assert!(lib.stem_layer_tracks("sep:1").unwrap().is_empty());
}

#[test]
fn a_failure_that_only_lost_its_file_is_queued_again() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    std::fs::write(dir.path().join("b.mp3"), b"bbbb").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    let k = key("dsp:1");
    lib.enqueue_stale(&k, dir.path()).unwrap();
    let a = lib.claim_job(1).unwrap().unwrap();
    lib.fail_job(
        &a,
        "cannot read file: No such file or directory (os error 2)",
        1,
        &k,
    )
    .unwrap();
    let b = lib.claim_job(1).unwrap().unwrap();
    lib.fail_job(&b, "corrupt", 1, &k).unwrap();
    assert_eq!(lib.outcome_counts().unwrap().failed, 2);
    // Only the one whose file was missing is tried again.
    assert_eq!(lib.enqueue_stale(&k, dir.path()).unwrap(), 1);
    assert_eq!(lib.claim_job(1).unwrap().unwrap().track_id, a.track_id);
}

#[test]
fn a_library_written_before_the_kind_column_is_read_and_filled() {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    std::fs::create_dir(&music).unwrap();
    for (name, body) in [("a.mp3", "aaaa"), ("b.mp3", "bbbb"), ("c.mp3", "cccc")] {
        std::fs::write(music.join(name), body).unwrap();
    }
    let db = dir.path().join("library.sqlite");
    let k = key("dsp:1");
    // The tables as the build before PF-06 made them, and its rows: no `kind`.
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta VALUES ('schema_version', '1');
             CREATE TABLE tracks (track_id TEXT PRIMARY KEY, path TEXT NOT NULL,
                 added_at INTEGER NOT NULL);
             CREATE TABLE files (path TEXT PRIMARY KEY, size INTEGER NOT NULL,
                 mtime_ns INTEGER NOT NULL, track_id TEXT NOT NULL REFERENCES tracks(track_id));
             CREATE TABLE analyses (track_id TEXT PRIMARY KEY REFERENCES tracks(track_id),
                 cache_key TEXT NOT NULL, outcome TEXT NOT NULL, analyzed_at INTEGER NOT NULL);",
        )
        .unwrap();
        for (name, outcome) in [
            ("a.mp3", r#"{"outcome":"complete","track_id":"x"}"#),
            ("b.mp3", r#"{"outcome":"failed","reason":"corrupt"}"#),
            (
                "c.mp3",
                r#"{"outcome":"failed","reason":"No such file or directory (os error 2)"}"#,
            ),
        ] {
            let path = music.join(name);
            let id = hash_file(&path).unwrap().to_string();
            let meta = std::fs::metadata(&path).unwrap();
            conn.execute(
                "INSERT INTO tracks VALUES (?1, ?2, 0)",
                params![id, path.to_string_lossy()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO files VALUES (?1, ?2, ?3, ?4)",
                params![
                    path.to_string_lossy(),
                    meta.len() as i64,
                    mtime_ns(&meta),
                    id
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO analyses VALUES (?1, ?2, ?3, 0)",
                params![id, k.key(), outcome],
            )
            .unwrap();
        }
    }
    let mut lib = Library::open(&db).unwrap();
    assert_eq!(
        lib.outcome_counts().unwrap(),
        OutcomeCounts {
            complete: 1,
            failed: 2
        }
    );
    assert_eq!(lib.scan(&music, &audio).unwrap().hashed, 0);
    assert_eq!(
        lib.enqueue_stale(&k, &music).unwrap(),
        1,
        "only the lost file"
    );
}

#[test]
fn mashup_pairs_are_kept_per_ordered_pair_and_inputs() {
    use dj_core::mashup::MashupFit;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.mp3"), b"aaaa").unwrap();
    std::fs::write(dir.path().join("b.mp3"), b"bbbb").unwrap();
    let mut lib = Library::in_memory().unwrap();
    lib.scan(dir.path(), &audio).unwrap();
    let ids: Vec<TrackId> = lib.tracks().unwrap().iter().map(|t| t.track_id).collect();
    let (a, b) = (ids[0], ids[1]);
    let fit = MashupFit {
        vocal: a,
        music: b,
        vocal_leaves: true,
        vocal_bar: 40,
        music_bar: 8,
        bars: 16,
        shift: -1,
        beats_ratio: 1.0,
        stretch: 0.02,
        score: 0.7,
    };
    assert_eq!(lib.mashup_pair(a, b, "x").unwrap(), None);
    lib.store_mashup_pair(a, b, "x", &[fit]).unwrap();
    lib.store_mashup_pair(b, a, "x", &[]).unwrap();
    assert_eq!(lib.mashup_pair(a, b, "x").unwrap(), Some(vec![fit]));
    // Nothing fits the other way: kept, so it is not computed again.
    assert_eq!(lib.mashup_pair(b, a, "x").unwrap(), Some(Vec::new()));
    // Other inputs (a layer measured again, another configuration): computed again.
    assert_eq!(lib.mashup_pair(a, b, "y").unwrap(), None);
}

/// A complete analysis as JSON, small but whole: no grid, a title and an artist.
fn complete_json(track: &str, title: &str) -> String {
    let k = key("dsp:1");
    let prov = serde_json::to_value(k.provenance()).unwrap();
    serde_json::json!({
        "outcome": "complete",
        "track_id": track,
        "provenance": prov,
        "source_sample_rate_hz": 44100,
        "source_channels": 2,
        "duration_s": 200.5,
        "bounds": {"start_s": 0.25, "end_s": 199.0},
        "loudness": {"integrated_lufs": -9.5, "true_peak_dbtp": -0.4,
            "short_term_lufs": [-10.0, -9.0], "short_term_hop_s": 1.0},
        "grid": null,
        "key": {"key": null, "confidence": 0.0, "tonalness": 0.1, "harmonic_ratio": 0.2},
        "sections": [],
        "cues": [],
        "energy": 0.625,
        "tags": {"title": title, "artist": "Invented Artist", "album": null, "bpm": null,
            "key": null}
    })
    .to_string()
}

#[test]
fn a_library_written_before_the_summary_column_is_summarized_and_still_read() {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    std::fs::create_dir(&music).unwrap();
    for (name, body) in [("a.mp3", "aaaa"), ("b.mp3", "bbbb"), ("c.mp3", "cccc")] {
        std::fs::write(music.join(name), body).unwrap();
    }
    let db = dir.path().join("library.sqlite");
    let k = key("dsp:1");
    let ids: Vec<String> = ["a.mp3", "b.mp3", "c.mp3"]
        .iter()
        .map(|n| hash_file(&music.join(n)).unwrap().to_string())
        .collect();
    // The analyses table as the build before the summary made it (with `kind`), and its rows.
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta VALUES ('schema_version', '1');
             CREATE TABLE tracks (track_id TEXT PRIMARY KEY, path TEXT NOT NULL,
                 added_at INTEGER NOT NULL);
             CREATE TABLE files (path TEXT PRIMARY KEY, size INTEGER NOT NULL,
                 mtime_ns INTEGER NOT NULL, track_id TEXT NOT NULL REFERENCES tracks(track_id));
             CREATE TABLE analyses (track_id TEXT PRIMARY KEY REFERENCES tracks(track_id),
                 cache_key TEXT NOT NULL, outcome TEXT NOT NULL, analyzed_at INTEGER NOT NULL,
                 kind TEXT);",
        )
        .unwrap();
        for (i, name) in ["a.mp3", "b.mp3", "c.mp3"].iter().enumerate() {
            let path = music.join(name);
            let meta = std::fs::metadata(&path).unwrap();
            conn.execute(
                "INSERT INTO tracks VALUES (?1, ?2, 0)",
                params![ids[i], path.to_string_lossy()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO files VALUES (?1, ?2, ?3, ?4)",
                params![
                    path.to_string_lossy(),
                    meta.len() as i64,
                    mtime_ns(&meta),
                    ids[i]
                ],
            )
            .unwrap();
        }
        let a = complete_json(&ids[0], "Song A");
        let b = serde_json::to_string(&failed_outcome()).unwrap();
        for (id, outcome, kind) in [(&ids[0], a, "complete"), (&ids[1], b, "failed")] {
            conn.execute(
                "INSERT INTO analyses VALUES (?1, ?2, ?3, 0, ?4)",
                params![id, k.key(), outcome, kind],
            )
            .unwrap();
        }
    }
    let lib = Library::open(&db).unwrap();
    let a: TrackId = TrackId(ids[0].parse().unwrap());
    let b: TrackId = TrackId(ids[1].parse().unwrap());
    let c: TrackId = TrackId(ids[2].parse().unwrap());
    let Some(AnalysisOutcome::Complete(full)) = lib.outcome(a).unwrap() else {
        panic!("a is complete");
    };
    let expected = dj_core::analysis::TrackSummary::of(&full);
    assert_eq!(expected.title.as_deref(), Some("Song A"));
    assert_eq!(expected.energy, 0.625);
    assert_eq!(
        lib.summary(a).unwrap(),
        Some(StoredSummary::Complete(Box::new(expected.clone())))
    );
    assert_eq!(lib.summary(b).unwrap(), Some(StoredSummary::Failed));
    assert_eq!(lib.summary(c).unwrap(), None);
    // Made once, on open: stored with its version.
    let (stored, version): (Option<String>, Option<u32>) = lib
        .conn
        .query_row(
            "SELECT summary, summary_version FROM analyses WHERE track_id = ?1",
            params![ids[0]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(stored.is_some());
    assert_eq!(version, Some(dj_core::analysis::TrackSummary::VERSION));
    // An earlier build writing beside this one leaves no summary: it is made when asked.
    lib.conn
        .execute(
            "INSERT INTO analyses (track_id, cache_key, outcome, analyzed_at, kind)
             VALUES (?1, ?2, ?3, 0, 'complete')",
            params![ids[2], k.key(), complete_json(&ids[2], "Song C")],
        )
        .unwrap();
    let Some(StoredSummary::Complete(s)) = lib.summary(c).unwrap() else {
        panic!("c is complete");
    };
    assert_eq!(s.title.as_deref(), Some("Song C"));
    // Opened again, it is stored.
    drop(lib);
    let lib = Library::open(&db).unwrap();
    let version: Option<u32> = lib
        .conn
        .query_row(
            "SELECT summary_version FROM analyses WHERE track_id = ?1",
            params![ids[2]],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(version, Some(dj_core::analysis::TrackSummary::VERSION));
    // An earlier build rewriting an analysis: the summary follows the new one.
    lib.conn
        .execute(
            "UPDATE analyses SET outcome = ?2 WHERE track_id = ?1",
            params![ids[2], complete_json(&ids[2], "Song C, again")],
        )
        .unwrap();
    let Some(StoredSummary::Complete(s)) = lib.summary(c).unwrap() else {
        panic!("c is complete");
    };
    assert_eq!(s.title.as_deref(), Some("Song C, again"));
}
