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
        // TX-01: the band-aware prediction (EQ and filters) moved the last club hole.
        "club" => record(14, 14, &[]),
        // Filter fades on phrase starts, 100 ms prediction and no interludes improved the real
        // set (86 of 94 pass), and cost one more echo-out hole here (predicted 4.5 LU; the
        // planner had nothing better at its weights). TX-03: the opening pair (a song that
        // fades out into one 40 BPM faster) has every option predicted to fail a gate; the
        // cut taken now lands 2.4 LU under the incoming body (S16, gate 2). TX-04: audition
        // rejects the cut that does not land and one hole for candidates that pass; one hole
        // is left where no candidate within eight renders passed. TX-09: a roll into a drop
        // where the hole was, and every gate met. The audit's body level gained analysis's
        // integrated-loudness floor (ADR 0023): the trap song's body over what it plays rose
        // from its 70th percentile (-15.4) to -14.0, as the planner has it, and the echo-out
        // into it measures 3.5 LU (predicted 2.7); none of the eight candidates auditioned
        // passes.
        "songs" => record(7, 6, &[("hole", 1)]),
        _ => unreachable!(),
    }
}

/// The recorded state of each set, with the small Beat This! model.
fn expected_small_model(set: &str) -> Record {
    match set {
        // TX-01: as with the fallback.
        "club" => record(14, 14, &[]),
        // TX-03: variety changes the songs' order and techniques; one more hole. TX-04: the
        // same count; audition found no passing candidate for those two. TX-05 (c3a6a56,
        // leaving and entering like a DJ): one hole gone; audition finds no passing
        // candidate for the last one. Unchanged by TX-06 and TX-07. TX-09: the big moments
        // (an echo hold, a reset, a roll) leave no hole: every gate met.
        "songs" => record(7, 7, &[]),
        _ => unreachable!(),
    }
}

/// S15: the planner's predicted hole and jump against the audit's, p90 of the error.
const PREDICTION_P90: (f64, f64) = (1.5, 1.5);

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
    // which CI does not have. Apple's activity source is off: it exists on macOS 27 only, so
    // the record would differ between Macs (ADR 0045).
    let config = tmp.join("config.toml");
    let tracker = if models.is_some() {
        "beat_this_small"
    } else {
        "dsp"
    };
    std::fs::write(
        &config,
        format!(
            "[analysis]\nbeat_tracker = \"{tracker}\"\n[analysis.stems]\nsystem_activity = false\n"
        ),
    )
    .unwrap();
    // `scripts/release --dry-run` runs this with the app's own engine (RL-11).
    let dj = std::env::var_os("DJ_TEST_DJ")
        .map_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_dj")), PathBuf::from);
    let output = Command::new(dj)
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
    let p90 = &s["prediction_p90"];
    let (hole, jump) = (p90[0].as_f64().unwrap(), p90[1].as_f64().unwrap());
    assert!(
        hole <= PREDICTION_P90.0 && jump <= PREDICTION_P90.1,
        "{set}: prediction error p90 {hole:.1} LU / {jump:.1} dB (S15)"
    );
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
        println!(
            "{set}: {} of {} transitions meet every gate; failing {:?}",
            got.passing, got.transitions, got.failing
        );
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
