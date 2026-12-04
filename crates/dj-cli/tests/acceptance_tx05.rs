//! M10 TX-05 acceptance on fixtures: with the songs' true vocal lines given to the planner and
//! the audit (`dj audit --vocals-from-truth`), no exit cuts a line (S11) and every transition
//! lands on the phrase (S10, a half phrase for short families, ADR 0050).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::PathBuf;
use std::process::Command;

use dj_fixtures::{WavFormat, catalog, render, write_fixture};

#[test]
fn songs_with_their_vocal_lines_keep_s10_and_s11() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("songs");
    std::fs::create_dir_all(&music).unwrap();
    let specs = catalog();
    let songs = dj_fixtures::songs();
    for song in &songs {
        let spec = specs.iter().find(|s| s.name == song.name).unwrap();
        // The truth file stays: it carries the vocal lines.
        write_fixture(&music, &render(spec), WavFormat::Pcm16).unwrap();
    }
    // DSP beats and no Apple activity: the same on every Mac (ADR 0045).
    let config = tmp.path().join("config.toml");
    std::fs::write(
        &config,
        "[analysis]\nbeat_tracker = \"dsp\"\n[analysis.stems]\nsystem_activity = false\n",
    )
    .unwrap();
    let out = tmp.path().join("audit");
    let summary = tmp.path().join("summary.json");
    let output = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_dj")))
        .arg("audit")
        .arg(&music)
        .arg("--config")
        .arg(&config)
        .arg("--out")
        .arg(&out)
        .arg("--no-clips")
        .arg("--vocals-from-truth")
        .arg("--summary")
        .arg(&summary)
        .arg("--db")
        .arg(tmp.path().join("songs.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .output()
        .unwrap();
    println!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let audit: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("audit.json")).unwrap()).unwrap();
    let transitions = audit["transitions"].as_array().unwrap();
    assert_eq!(transitions.len(), songs.len() - 1);
    let mut judged = 0;
    for t in transitions {
        let card = &t["scorecard"];
        let name = t["variant"].as_str().unwrap();
        if let Some(cut) = card["vocal_cut"].as_bool() {
            judged += 1;
            assert!(!cut, "{name} cuts a vocal line (S11)");
        }
        assert_ne!(card["on_phrase"], false, "{name} is off the phrase (S10)");
    }
    assert!(
        judged >= songs.len() / 2,
        "S11 judged on {judged} transitions only"
    );
}
