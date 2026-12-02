//! M8 acceptance: the transition scorecard (ADR 0022) on fixture sets, through `dj audit`.
//!
//! The gates fail today; that is where M8 starts (docs/transitions/plan.md). Each set's
//! failures are recorded below, per gate. A change that alters them, better or worse, fails
//! this test until the record is updated: improvements are recorded ticket by ticket, until
//! every gate is green and the record is empty.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use dj_fixtures::{WavFormat, catalog, render, write_fixture};

/// M3's club library (see acceptance_m3.rs): tempos, keys and structures DJs mix.
const CLUB: &[&str] = &[
    "house_124_am",
    "house_48k_124",
    "irregular_structure_124",
    "beatless_intro_124",
    "quiet_122",
    "drift_linear_122_126",
    "tempo_change_120_128",
    "kick_only_128",
    "halftime_140",
    "hiphop_85",
    "dnb_170",
    "dembow_96",
    "wobble_100",
    "waltz_3_4_120",
    "atonal_percussion_118",
];

/// How a set fares: transitions, how many meet every gate, and failures per gate.
#[derive(Debug, PartialEq, Eq)]
struct Record {
    transitions: usize,
    passing: usize,
    failing: BTreeMap<String, usize>,
}

fn record(transitions: usize, passing: usize, failing: &[(&str, usize)]) -> Record {
    Record {
        transitions,
        passing,
        failing: failing.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
    }
}

/// The recorded state of each set, with the DSP fallback (no model files).
fn expected_dsp(set: &str) -> Record {
    match set {
        // TR-04: S7 measures each song's hit at each beat (ADR 0022); grids follow drifting
        // tempo closely enough that the last beat-offset failure is gone. TR-05: key
        // confidence from agreement across the track; one entry fewer below body level.
        "club" => record(14, 6, &[("entry below body", 4), ("hole", 6), ("jump", 4)]),
        "songs" => record(
            7,
            0,
            &[
                ("entry below body", 2),
                ("exit below body", 1),
                ("hole", 7),
                ("jump", 6),
            ],
        ),
        _ => unreachable!(),
    }
}

/// The recorded state of each set, with the small Beat This! model.
fn expected_small_model(set: &str) -> Record {
    match set {
        // TR-05: with key confidence from agreement across the track, and unsure keys costing
        // a prior, the planner picks other pairs: the key clash and the stretch are gone.
        "club" => record(14, 7, &[("entry below body", 3), ("hole", 2), ("jump", 5)]),
        // TR-04: S7 measures each song's hit at each beat (ADR 0022). With the new grids the
        // planner picks another entry, below body level (TR-10 owns loudness).
        "songs" => record(
            7,
            0,
            &[
                ("downbeats do not line up", 1),
                ("entry below body", 2),
                ("exit below body", 1),
                ("hole", 7),
                ("jump", 6),
            ],
        ),
        _ => unreachable!(),
    }
}

fn models() -> Option<PathBuf> {
    std::env::var_os("DJ_MODELS_DIR").map(PathBuf::from)
}

/// Renders the fixtures `names` into a folder and audits a set through them.
fn audit(tmp: &Path, set: &str, names: &[String], models: Option<&Path>) -> Record {
    let music = tmp.join(set);
    std::fs::create_dir_all(&music).unwrap();
    let specs = catalog();
    for name in names {
        let spec = specs.iter().find(|s| &s.name == name).expect(name);
        let path = write_fixture(&music, &render(spec), WavFormat::Pcm16).unwrap();
        let _ = std::fs::remove_file(path.with_extension("truth.json"));
    }
    let out = tmp.join(format!("{set}-audit"));
    let summary = tmp.join(format!("{set}-summary.json"));
    // Pin the beat tracker: with model files present the default would pick the full model,
    // which CI does not have.
    let config = tmp.join("config.toml");
    let tracker = if models.is_some() {
        "beat_this_small"
    } else {
        "dsp"
    };
    std::fs::write(
        &config,
        format!("[analysis]\nbeat_tracker = \"{tracker}\"\n"),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("audit")
        .arg("--config")
        .arg(&config)
        .arg(&music)
        .arg("--out")
        .arg(&out)
        .arg("--no-clips")
        .arg("--summary")
        .arg(&summary)
        .arg("--db")
        .arg(tmp.join(format!("{set}.sqlite")))
        .arg("--models")
        .arg(models.map_or_else(|| tmp.join("no-models"), Path::to_path_buf))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    println!("== {set}\n{stdout}");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let s: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&summary).unwrap()).unwrap();
    Record {
        transitions: s["transitions"].as_u64().unwrap() as usize,
        passing: s["passing"].as_u64().unwrap() as usize,
        failing: s["failing"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    p[0].as_str().unwrap().to_owned(),
                    p[1].as_u64().unwrap() as usize,
                )
            })
            .collect(),
    }
}

fn run(models: Option<&Path>, expected: fn(&str) -> Record) {
    let tmp = tempfile::tempdir().unwrap();
    let songs: Vec<String> = dj_fixtures::songs().into_iter().map(|s| s.name).collect();
    let club: Vec<String> = CLUB.iter().map(|s| (*s).to_owned()).collect();
    let mut changed = Vec::new();
    for (set, names) in [("club", club), ("songs", songs)] {
        let got = audit(tmp.path(), set, &names, models);
        let want = expected(set);
        if got != want {
            changed.push(format!("{set}: recorded {want:?}\n       now {got:?}"));
        }
    }
    assert!(
        changed.is_empty(),
        "the scorecard changed; if this is an improvement, update the record in this file \
         (and docs/acceptance/m8.md):\n{}",
        changed.join("\n")
    );
}

#[test]
fn scorecard_with_the_dsp_fallback() {
    run(None, expected_dsp);
}

#[test]
fn scorecard_with_the_small_model() {
    let Some(dir) = models() else {
        println!("skipped: no model files (run scripts/fetch-models --set small)");
        return;
    };
    run(Some(&dir), expected_small_model);
}
