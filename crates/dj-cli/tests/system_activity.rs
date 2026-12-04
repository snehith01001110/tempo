//! Apple's Music Understanding framework as an activity source (ST-06): the analysis stores its
//! answer once per track, tracks analysed earlier get one too, and nothing changes where the
//! framework is absent. Two ignored probes measure its agreement with the fixtures' truth and,
//! on the real set, with the vocal stem (aggregate numbers only).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::{Path, PathBuf};
use std::process::Command;

use dj_analysis::activity::{from_frames, from_stem_layer};
use dj_core::analysis::AnalysisOutcome;
use dj_core::config::ActivityConfig;
use dj_core::stems::{SYSTEM_ACTIVITY_SOURCE, SeparatorGrade, Stem, VocalLine};
use dj_fixtures::{WavFormat, find, render, write_fixture};
use dj_library::Library;

fn dj() -> Command {
    Command::new(env!("CARGO_BIN_EXE_dj"))
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Whether this build has the bridge and this Mac the framework (macOS 27 or later).
fn framework_here() -> bool {
    if !cfg!(dj_music_understanding) {
        return false;
    }
    let out = Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .unwrap();
    let version = String::from_utf8_lossy(&out.stdout);
    version
        .trim()
        .split('.')
        .next()
        .and_then(|m| m.parse::<u32>().ok())
        .is_some_and(|m| m >= 27)
}

fn analyze(dir: &Path, db: &Path, models: &Path, config: Option<&Path>) {
    let mut cmd = dj();
    cmd.arg("analyze")
        .arg(dir)
        .arg("--db")
        .arg(db)
        .arg("--models")
        .arg(models)
        .args(["--workers", "1"]);
    if let Some(c) = config {
        cmd.arg("--config").arg(c);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "dj analyze failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn the_answer_is_stored_once_and_earlier_tracks_get_one() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("music");
    std::fs::create_dir_all(&dir).unwrap();
    write_fixture(
        &dir,
        &render(&find("key_08a_am").unwrap()),
        WavFormat::Pcm16,
    )
    .unwrap();
    let db = tmp.path().join("library.sqlite");
    let no_models = tmp.path().join("no-models");
    std::fs::create_dir_all(&no_models).unwrap();
    // First analysed with the source off: no answer.
    let off = tmp.path().join("off.toml");
    std::fs::write(&off, "[analysis.stems]\nsystem_activity = false\n").unwrap();
    analyze(&dir, &db, &no_models, Some(&off));
    let lib = Library::open(&db).unwrap();
    let id = lib.tracks().unwrap()[0].track_id;
    assert!(!lib.has_system_activity(id, SYSTEM_ACTIVITY_SOURCE).unwrap());
    drop(lib);
    // Analysed again with the defaults: a cache hit, and the answer is filled in behind it.
    analyze(&dir, &db, &no_models, None);
    let lib = Library::open(&db).unwrap();
    let stored = lib.system_activity(id, SYSTEM_ACTIVITY_SOURCE).unwrap();
    if !framework_here() {
        assert_eq!(stored, None, "no framework, no answer, and nothing failed");
        return;
    }
    let frames = stored.expect("an answer where the framework is");
    assert_eq!(frames.frames.len(), 4);
    assert!((frames.hop_s - 0.05).abs() < 0.01);
    assert!(!frames.os_build.is_empty());
    drop(lib);
    // A third run leaves it as it was.
    analyze(&dir, &db, &no_models, None);
    let lib = Library::open(&db).unwrap();
    assert_eq!(
        lib.system_activity(id, SYSTEM_ACTIVITY_SOURCE).unwrap(),
        Some(frames)
    );
}

/// Frame-wise agreement (50 ms frames) between where a source says the voice sings and where
/// the reference says it does: (agreeing frames, frames, reference-sung frames, of those the
/// source also marks).
#[derive(Default)]
struct Agreement {
    agree: u64,
    total: u64,
    sung: u64,
    found: u64,
}

impl Agreement {
    fn add(&mut self, reference: bool, source: bool) {
        self.total += 1;
        self.agree += u64::from(reference == source);
        self.sung += u64::from(reference);
        self.found += u64::from(reference && source);
    }

    fn report(&self, what: &str) {
        println!(
            "{what}: agreement {:.1} % of {} frames; sung found {:.1} % of {}",
            100.0 * self.agree as f64 / self.total.max(1) as f64,
            self.total,
            100.0 * self.found as f64 / self.sung.max(1) as f64,
            self.sung
        );
    }
}

fn inside(spans: &[(f64, f64)], t: f64) -> bool {
    spans.iter().any(|&(a, b)| a <= t && t < b)
}

/// For each reference line, how far (beats) the nearest line of the source starts and ends
/// from it; `None` where the source has no line.
fn line_offsets(reference: &[VocalLine], source: &[VocalLine]) -> Vec<Option<(u32, u32)>> {
    reference
        .iter()
        .map(|r| {
            source
                .iter()
                .map(|s| {
                    (
                        r.start_beat.abs_diff(s.start_beat),
                        r.end_beat.abs_diff(s.end_beat),
                    )
                })
                .min_by_key(|(a, b)| a + b)
        })
        .collect()
}

fn print_offsets(what: &str, offsets: &[Option<(u32, u32)>]) {
    let n = offsets.len();
    let none = offsets.iter().filter(|o| o.is_none()).count();
    let within_one = offsets
        .iter()
        .flatten()
        .filter(|(a, b)| *a <= 1 && *b <= 1)
        .count();
    let mut worst: Vec<u32> = offsets.iter().flatten().map(|(a, b)| *a.max(b)).collect();
    worst.sort_unstable();
    println!(
        "{what}: {n} lines; start and end within one beat {within_one}; no line near {none}; \
         median worst end {}",
        worst
            .get(worst.len() / 2)
            .map_or("—".to_owned(), u32::to_string)
    );
}

/// ST-06's agreement with the fixtures' exact vocal lines. Needs `fixtures/out` and the
/// framework; `DJ_MODELS_DIR` for the small model's grid (else the DSP grid).
#[test]
#[ignore = "a probe: needs fixtures/out and macOS 27"]
fn probe_fixtures_against_truth() {
    assert!(framework_here(), "needs the framework");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("music");
    std::fs::create_dir_all(&dir).unwrap();
    let out = repo().join("fixtures/out");
    let mut sung = Vec::new();
    for entry in std::fs::read_dir(&out).unwrap() {
        let p = entry.unwrap().path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(stem) = name.strip_suffix(".truth.json") else {
            continue;
        };
        let truth: dj_fixtures::GroundTruth =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        if truth.vocal_lines.is_empty() {
            continue;
        }
        std::fs::copy(
            out.join(format!("{stem}.wav")),
            dir.join(format!("{stem}.wav")),
        )
        .unwrap();
        sung.push((stem.to_owned(), truth));
    }
    let db = tmp.path().join("library.sqlite");
    let models = std::env::var_os("DJ_MODELS_DIR").map_or_else(
        || {
            let m = tmp.path().join("no-models");
            std::fs::create_dir_all(&m).unwrap();
            m
        },
        PathBuf::from,
    );
    analyze(&dir, &db, &models, None);
    let lib = Library::open(&db).unwrap();
    let cfg = ActivityConfig::default();
    let mut all = Agreement::default();
    let mut offsets = Vec::new();
    for row in lib.tracks().unwrap() {
        let name = row.path.file_stem().unwrap().to_string_lossy().into_owned();
        let (_, truth) = sung.iter().find(|(n, _)| *n == name).unwrap();
        let Some(AnalysisOutcome::Complete(analysis)) = row.outcome else {
            panic!("{name} not analysed");
        };
        let beats: Vec<f64> = analysis
            .grid
            .as_ref()
            .unwrap()
            .beats
            .iter()
            .map(|b| b.time_s)
            .collect();
        let frames = lib
            .system_activity(row.track_id, SYSTEM_ACTIVITY_SOURCE)
            .unwrap()
            .unwrap();
        let spans: Vec<(f64, f64)> = truth
            .vocal_lines
            .iter()
            .map(|l| (l.start_s, l.end_s))
            .collect();
        let vocal = frames.frames(Stem::Vocals).unwrap_or_default();
        let mut one = Agreement::default();
        for (i, v) in vocal.iter().enumerate() {
            let t = i as f64 * frames.hop_s;
            one.add(inside(&spans, t), *v >= 128);
            all.add(inside(&spans, t), *v >= 128);
        }
        one.report(&name);
        let apple = from_frames(&frames, &beats, &cfg)
            .vocal_lines
            .unwrap_or_default();
        let reference = dj_analysis::activity::vocal_lines(
            &beats
                .iter()
                .enumerate()
                .map(|(i, &b)| {
                    let e = beats.get(i + 1).copied().unwrap_or(b + 0.5);
                    if inside(&spans, 0.5 * (b + e)) {
                        1.0
                    } else {
                        0.0
                    }
                })
                .collect::<Vec<f32>>(),
            &beats,
            &cfg,
        );
        offsets.extend(line_offsets(&reference, &apple));
    }
    all.report("all sung fixtures");
    print_offsets("lines", &offsets);
}

/// ST-06's agreement with the vocal stem on the real set (personal build's stems layer),
/// aggregate only. `DJ_ST06_DB` names a library whose tracks were analysed (so the answers
/// were stored) and some separated.
#[test]
#[ignore = "a probe: needs a real library with stems (DJ_ST06_DB)"]
fn probe_real_set_against_vocal_stem() {
    let db = PathBuf::from(std::env::var_os("DJ_ST06_DB").expect("DJ_ST06_DB"));
    let separator = std::env::var("DJ_ST06_SEPARATOR").unwrap_or("htdemucs:abaac48b:1".into());
    let lib = Library::open(&db).unwrap();
    let cfg = ActivityConfig::default();
    let with_stems = lib.stem_layer_tracks(&separator).unwrap();
    let mut answered = 0;
    let mut tracks = 0;
    let mut per_beat = Agreement::default();
    let mut offsets = Vec::new();
    let mut apple_sings = 0;
    let mut stems_sing = 0;
    let mut drums = Agreement::default();
    for row in lib.tracks().unwrap() {
        tracks += 1;
        let Some(frames) = lib
            .system_activity(row.track_id, SYSTEM_ACTIVITY_SOURCE)
            .unwrap()
        else {
            continue;
        };
        answered += 1;
        let Some(AnalysisOutcome::Complete(analysis)) = row.outcome else {
            continue;
        };
        let Some(grid) = &analysis.grid else {
            continue;
        };
        let beats: Vec<f64> = grid.beats.iter().map(|b| b.time_s).collect();
        let apple = from_frames(&frames, &beats, &cfg);
        if apple.vocal_lines.as_ref().is_some_and(|l| !l.is_empty()) {
            apple_sings += 1;
        }
        if !with_stems.contains(&row.track_id) {
            continue;
        }
        let Some(layer) = lib
            .stem_layer(row.track_id, &separator)
            .unwrap()
            .filter(|l| l.beats == dj_core::stems::beats_digest(&beats))
        else {
            continue;
        };
        let stems = from_stem_layer(&layer, SeparatorGrade::Playback, &beats, &cfg);
        let stem_lines = stems.vocal_lines.clone().unwrap_or_default();
        if !stem_lines.is_empty() {
            stems_sing += 1;
        }
        let apple_lines = apple.vocal_lines.clone().unwrap_or_default();
        let in_line =
            |lines: &[VocalLine], i: u32| lines.iter().any(|l| l.start_beat <= i && i < l.end_beat);
        for i in 0..beats.len() as u32 {
            per_beat.add(in_line(&stem_lines, i), in_line(&apple_lines, i));
        }
        if let (Some(a), Some(s)) = (apple.stem(Stem::Drums), stems.stem(Stem::Drums)) {
            for (x, y) in s.iter().zip(a) {
                drums.add(*x >= 0.5, *y >= 0.5);
            }
        }
        offsets.extend(line_offsets(&stem_lines, &apple_lines));
    }
    println!(
        "tracks {tracks}, with an answer {answered}, Apple finds a vocal line in {apple_sings}"
    );
    println!("tracks with stems compared: {stems_sing} sing by their vocal stem");
    per_beat.report("beats inside a vocal line, Apple against the vocal stem");
    drums.report("beats with drums (activity ≥ 0.5), Apple against the drum stem");
    print_offsets("vocal-stem lines", &offsets);
}
