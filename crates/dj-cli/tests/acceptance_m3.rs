//! M3 acceptance: `dj render --auto` mixes a fixture library, measured on the render.
//!
//! Set `M3_RENDER=<wav>` and `M3_SET=<set-list json>` to evaluate an existing render instead.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::{Path, PathBuf};
use std::process::Command;

use dj_fixtures::{WavFormat, catalog, render, write_fixture};

/// A DJ library across tempos, keys and structures: club tracks, a tempo drift and a tempo
/// change, half-time, hip-hop and drum & bass (85 ↔ 170), a beatless intro, a quiet master, a
/// waltz (untrusted 4/4 meter), atonal percussion and an irregular structure.
const LIBRARY: &[&str] = &[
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

/// Highest allowed sample peak (the limiter's ceiling is −1 dBTP), in dBFS.
const MAX_PEAK_DBFS: f64 = -0.9;
/// A 1-second window quieter than this counts as silence, in dBFS RMS.
const SILENCE_DBFS: f64 = -50.0;

fn models() -> Option<PathBuf> {
    std::env::var_os("DJ_MODELS_DIR").map(PathBuf::from)
}

struct Transition {
    template: String,
    from: String,
    to: String,
    start_s: f64,
    end_s: f64,
}

fn read_set(path: &Path) -> (Vec<Transition>, f64) {
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let name = |p: &serde_json::Value| {
        Path::new(p.as_str().unwrap())
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    let transitions = v["transitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| Transition {
            template: t["template"].as_str().unwrap().to_owned(),
            from: name(&t["from"]),
            to: name(&t["to"]),
            start_s: t["start_s"].as_f64().unwrap(),
            end_s: t["end_s"].as_f64().unwrap(),
        })
        .collect();
    let end = v["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["end_s"].as_f64().unwrap())
        .fold(0.0, f64::max);
    (transitions, end)
}

fn read_wav(path: &Path) -> (u32, Vec<f32>, Vec<f32>) {
    let mut r = hound::WavReader::open(path).unwrap();
    let sr = r.spec().sample_rate;
    let s: Vec<f32> = r.samples::<f32>().map(Result::unwrap).collect();
    let l = s.iter().step_by(2).copied().collect();
    let rr = s.iter().skip(1).step_by(2).copied().collect();
    (sr, l, rr)
}

fn evaluate(wav: &Path, set: &Path) {
    let (sr, l, r) = read_wav(wav);
    let (transitions, set_end) = read_set(set);

    // Loudness through each transition is judged by the M8 scorecard (acceptance_m8.rs, on
    // this same library): the band this test used to apply was taken from the level at the
    // transition's own start, so starting inside a fade-out counted as in range.
    println!("transitions:");
    for t in &transitions {
        println!(
            "  {:>15} {:>24} -> {:<24} {:.1}..{:.1} s",
            t.template, t.from, t.to, t.start_s, t.end_s
        );
    }
    let mut failures: Vec<String> = Vec::new();

    // No clipping.
    let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
    let peak_db = 20.0 * f64::from(peak).log10();
    println!("sample peak {peak_db:.2} dBFS");
    if peak_db > MAX_PEAK_DBFS {
        failures.push(format!("peak {peak_db:.2} dBFS"));
    }

    // No silence from the first sound to the end of the last track.
    let win = sr as usize;
    let end = ((set_end * f64::from(sr)) as usize).min(l.len());
    let mut quietest = f64::INFINITY;
    let mut quietest_at = 0.0;
    let mut i = 0;
    while i + win <= end {
        let e: f64 = (i..i + win)
            .map(|k| f64::from(l[k]) * f64::from(l[k]) + f64::from(r[k]) * f64::from(r[k]))
            .sum::<f64>()
            / (2 * win) as f64;
        let db = 10.0 * e.max(1e-30).log10();
        if db < quietest {
            quietest = db;
            quietest_at = i as f64 / f64::from(sr);
        }
        i += win / 2;
    }
    println!("quietest 1 s window {quietest:.1} dBFS at {quietest_at:.1} s");
    if quietest < SILENCE_DBFS {
        failures.push(format!("silence: {quietest:.1} dBFS at {quietest_at:.1} s"));
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn render_auto_mixes_a_fixture_library_without_jumps_clipping_or_silence() {
    if let (Some(wav), Some(set)) = (std::env::var_os("M3_RENDER"), std::env::var_os("M3_SET")) {
        evaluate(Path::new(&wav), Path::new(&set));
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    let specs = catalog();
    for name in LIBRARY {
        let spec = specs.iter().find(|s| s.name == *name).expect(name);
        let path = write_fixture(&music, &render(spec), WavFormat::Pcm16).unwrap();
        let truth = path.with_extension("truth.json");
        let _ = std::fs::remove_file(truth);
    }
    let wav = tmp.path().join("set.wav");
    let set = tmp.path().join("set.json");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dj"));
    cmd.args(["render", "--auto"])
        .arg(&music)
        .arg(&wav)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--set-list")
        .arg(&set)
        .arg("--models")
        .arg(models().unwrap_or_else(|| tmp.path().join("no-models")));
    let out = cmd.output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    evaluate(&wav, &set);
}
