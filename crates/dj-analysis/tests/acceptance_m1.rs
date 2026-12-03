//! Milestone M1 acceptance (build brief section 5 and docs/acceptance/m1.md).
//!
//! On every synthetic fixture: BPM within 0.1%, beats within 5 ms, downbeat phase correct, key
//! correct, section boundaries on the generated boundaries, low meter confidence where the
//! meter cannot be determined. Run with the small Beat This! model (all fixtures must pass)
//! and with the DSP fallback (all but the named limitations must pass).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use std::collections::BTreeSet;
use std::path::PathBuf;

use dj_analysis::{Analyzer, ResolvedTracker};
use dj_core::config::{AnalysisConfig, BeatTrackerChoice};
use dj_core::decode::Decoder;
use dj_fixtures::FixtureSpec;
use support::Evaluation;

/// Fixtures the DSP fallback (no model files) does not yet analyze to the M1 bar. With a
/// model they all pass. Each needs the model's judgement of where the beat is:
/// - dnb_170: tracked at half time (allowed) but on the off-beat parity in places.
/// - swing_96: swung sixteenths pull stretches of the grid half a beat off.
const KNOWN_DSP_LIMITATIONS: &[&str] = &["dnb_170", "swing_96"];

/// The M8 songs (vocals, fade-outs, half-time feels, beatless openings) the analysis does not
/// yet get right (docs/transitions/plan.md, TR-04). Each entry that starts passing must be
/// removed, so the lists only shrink. Why each still fails, with either model:
/// - ballad_beatless_76: its first minute has no drums; pad and bass attacks register 5 to 15
///   ms late, which tilts the line to a worst beat about 6 ms off.
/// - hiphop_cold_90: its outro is the single closing hit (bar 53), shorter than
///   `min_section_bars`; the mix map reports such cold endings (TR-08).
/// - rock_live_drift_120: the wobble is followed to within 5.6 ms at worst, against 5 ms.
/// - edm_drop_128 (small model only): it beats on the off-beat hats in the kick-only intro and
///   outro; the full model, the default, gets them right.
const SONGS_FAILING_DSP: &[&str] = &[
    "ballad_beatless_76",
    "edm_drop_128",
    "hiphop_cold_90",
    "rnb_halftime_70",
    "rock_live_drift_120",
];
/// As above, with the small Beat This! model.
const SONGS_FAILING_SMALL_MODEL: &[&str] = &[
    "ballad_beatless_76",
    "edm_drop_128",
    "hiphop_cold_90",
    "rock_live_drift_120",
];
/// As above, with the full Beat This! model (the default).
const SONGS_FAILING_FULL_MODEL: &[&str] = &[
    "ballad_beatless_76",
    "hiphop_cold_90",
    "rock_live_drift_120",
];

/// The fixtures M1 was accepted on: the catalog without the M8 songs.
fn m1_catalog() -> Vec<FixtureSpec> {
    let songs: BTreeSet<String> = dj_fixtures::songs().into_iter().map(|s| s.name).collect();
    dj_fixtures::catalog()
        .into_iter()
        .filter(|s| !songs.contains(&s.name))
        .collect()
}

/// Analyzes the M1 fixtures on a few threads (one analyzer each) and evaluates them.
fn evaluate_all(with_models: bool, choice: BeatTrackerChoice) -> Vec<Evaluation> {
    evaluate(m1_catalog(), with_models, choice)
}

/// Analyzes `specs` on a few threads (one analyzer each) and evaluates them.
fn evaluate(
    specs: Vec<FixtureSpec>,
    with_models: bool,
    choice: BeatTrackerChoice,
) -> Vec<Evaluation> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .clamp(1, 6);
    let chunks: Vec<Vec<FixtureSpec>> = specs
        .chunks(specs.len().div_ceil(threads))
        .map(<[FixtureSpec]>::to_vec)
        .collect();
    let mut out: Vec<Evaluation> = std::thread::scope(|scope| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|chunk| {
                scope.spawn(move || {
                    let mut analyzer = support::analyzer(with_models, choice);
                    chunk
                        .iter()
                        .map(|spec| {
                            let r = dj_fixtures::render(spec);
                            let a = support::analyze(&mut analyzer, &r);
                            support::evaluate(&a, &r.truth, !with_models)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[test]
fn m1_fixtures_with_the_dsp_fallback() {
    let results = evaluate_all(false, BeatTrackerChoice::Dsp);
    for e in &results {
        println!("{}", e.line());
    }
    let failing: BTreeSet<&str> = results
        .iter()
        .filter(|e| !e.passes())
        .map(|e| e.name.as_str())
        .collect();
    let known: BTreeSet<&str> = KNOWN_DSP_LIMITATIONS.iter().copied().collect();
    assert_eq!(
        failing, known,
        "the DSP fallback must pass every fixture except the documented limitations \
         (update KNOWN_DSP_LIMITATIONS and docs/acceptance/m1.md if one now passes)"
    );
    assert_eq!(results.len(), m1_catalog().len());
}

/// The songs that fail, against the documented list: improving one means updating the list.
fn check_songs(results: &[Evaluation], known: &[&str], what: &str) {
    for e in results {
        println!("{}", e.line());
    }
    let failing: BTreeSet<&str> = results
        .iter()
        .filter(|e| !e.passes())
        .map(|e| e.name.as_str())
        .collect();
    let known: BTreeSet<&str> = known.iter().copied().collect();
    assert_eq!(
        failing, known,
        "M8 songs failing with {what} changed: remove the ones that now pass from the list \
         (TR-04 shrinks it); a new failure is a regression"
    );
}

#[test]
fn m8_songs_with_the_dsp_fallback() {
    let results = evaluate(dj_fixtures::songs(), false, BeatTrackerChoice::Dsp);
    check_songs(&results, SONGS_FAILING_DSP, "the DSP fallback");
}

#[test]
fn m8_songs_with_the_small_model() {
    if support::models_dir().is_none() {
        println!("skipped: no model files (run scripts/fetch-models --set small)");
        return;
    }
    let results = evaluate(dj_fixtures::songs(), true, BeatTrackerChoice::BeatThisSmall);
    check_songs(&results, SONGS_FAILING_SMALL_MODEL, "the small model");
}

/// The full model is the default but too large for CI: this runs where its file is present
/// (`scripts/fetch-models`).
#[test]
fn m8_songs_with_the_full_model() {
    if !support::models_dir().is_some_and(|d| d.join("beat_this.onnx").is_file()) {
        println!("skipped: no full model file (run scripts/fetch-models)");
        return;
    }
    let results = evaluate(dj_fixtures::songs(), true, BeatTrackerChoice::BeatThisFull);
    for e in &results {
        assert!(
            e.tracker.starts_with("beat_this_full"),
            "{}: {}",
            e.name,
            e.tracker
        );
    }
    check_songs(&results, SONGS_FAILING_FULL_MODEL, "the full model");
}

#[test]
fn m1_fixtures_with_the_small_model() {
    if support::models_dir().is_none() {
        println!("skipped: no model files (run scripts/fetch-models --set small)");
        return;
    }
    let results = evaluate_all(true, BeatTrackerChoice::BeatThisSmall);
    for e in &results {
        println!("{}", e.line());
        assert!(
            e.tracker.starts_with("beat_this_small"),
            "{}: {}",
            e.name,
            e.tracker
        );
    }
    let failing: Vec<&str> = results
        .iter()
        .filter(|e| !e.passes())
        .map(|e| e.name.as_str())
        .collect();
    assert!(failing.is_empty(), "fixtures failing M1: {failing:?}");
}

/// Refined beats land at the same point of the attack whatever the drum sound: the sharp and
/// soft kick twins share a grid, and their mean signed beat errors may differ by at most this.
const ATTACK_INVARIANCE_MS: f64 = 2.0;

#[test]
fn refined_beats_are_attack_invariant() {
    let modes: Vec<bool> = if support::models_dir().is_some() {
        vec![false, true]
    } else {
        vec![false]
    };
    for with_models in modes {
        let mut analyzer = support::analyzer(with_models, BeatTrackerChoice::BeatThisSmall);
        let mut signed = Vec::new();
        for name in ["kick_sharp_126", "kick_soft_126"] {
            let r = dj_fixtures::render(&dj_fixtures::find(name).unwrap());
            let e = support::evaluate(&support::analyze(&mut analyzer, &r), &r.truth, false);
            assert!(e.passes(), "{}", e.line());
            signed.push(e.beat_mean_signed_ms);
        }
        let diff = (signed[0] - signed[1]).abs();
        println!(
            "models={with_models}: sharp {:+.2} ms, soft {:+.2} ms, difference {diff:.2} ms",
            signed[0], signed[1]
        );
        assert!(
            diff <= ATTACK_INVARIANCE_MS,
            "attack-dependent offset {diff:.2} ms"
        );
    }
}

fn mp3(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/mp3")
        .join(name)
}

#[test]
fn mp3_files_analyze_against_the_source_truth() {
    let truth: dj_fixtures::GroundTruth =
        serde_json::from_str(&std::fs::read_to_string(mp3("mp3_source_124.truth.json")).unwrap())
            .unwrap();
    let decoder = dj_analysis::decode::SymphoniaDecoder;
    let mut analyzer = support::analyzer(false, BeatTrackerChoice::Dsp);
    let id = dj_core::ids::TrackId(dj_core::ids::Digest::of_bytes(b"mp3"));
    // Gapless encodes: beats match the source within 5 ms (lossy coding, same timing).
    for name in ["mp3_source_124.cbr128.mp3", "mp3_source_124.vbr4.mp3"] {
        let (a, _) = analyzer.analyze_file(&decoder, &mp3(name), id).unwrap();
        let e = support::evaluate(&a, &truth, true);
        println!("{name}: {}", e.line());
        assert!(e.passes(), "{name}");
        assert_eq!(a.tags.bpm.as_ref().and_then(|t| t.parsed), Some(124.0));
    }
    // Without a LAME tag the 1105-frame encoder delay stays in the audio: every beat is late by
    // exactly that much, consistently (analysis and playback decode identically).
    let (a, _) = analyzer
        .analyze_file(&decoder, &mp3("mp3_source_124.cbr128.nolametag.mp3"), id)
        .unwrap();
    let delay_s = 1105.0 / 44_100.0;
    let mut shifted = truth.clone();
    for b in &mut shifted.beats {
        b.time_s += delay_s;
    }
    let e = support::evaluate(&a, &shifted, true);
    println!("no LAME tag (truth shifted by 25.06 ms): {}", e.line());
    assert!(
        e.beat_max_ms <= support::BEAT_TOLERANCE_S * 1e3,
        "{}",
        e.line()
    );
}

/// AAC-LC, HE-AAC and ALAC through the system decoder (RL-01, ADR 0039): beats land where the
/// source's truth says, within the same tolerances as the MP3 encodes, which proves the
/// encoder delay is trimmed.
#[cfg(target_os = "macos")]
#[test]
fn m4a_files_analyze_against_the_source_truth() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/m4a");
    let truth: dj_fixtures::GroundTruth = serde_json::from_str(
        &std::fs::read_to_string(dir.join("mp3_source_124.truth.json")).unwrap(),
    )
    .unwrap();
    let decoder = dj_analysis::decode::FileDecoder::new();
    let mut analyzer = support::analyzer(false, BeatTrackerChoice::Dsp);
    let id = dj_core::ids::TrackId(dj_core::ids::Digest::of_bytes(b"m4a"));
    for name in [
        "mp3_source_124.aac128.m4a",
        "mp3_source_124.heaac48.m4a",
        "mp3_source_124.alac.m4a",
    ] {
        let (a, _) = analyzer
            .analyze_file(&decoder, &dir.join(name), id)
            .unwrap();
        let e = support::evaluate(&a, &truth, true);
        println!("{name}: {}", e.line());
        assert!(e.passes(), "{name}: {}", e.line());
        assert_eq!(a.provenance.decoder, decoder.id());
    }
}

#[test]
fn corrupt_model_files_fall_back_to_dsp() {
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "mel_spectrogram.onnx",
        "beat_this_small.onnx",
        "beat_this.onnx",
    ] {
        std::fs::write(dir.path().join(file), b"not a model").unwrap();
    }
    let analyzer = Analyzer::new(
        AnalysisConfig {
            beat_tracker: BeatTrackerChoice::Auto,
            ..AnalysisConfig::default()
        },
        Some(dir.path()),
    );
    assert_eq!(analyzer.resolved_tracker(), ResolvedTracker::Dsp);
    assert_eq!(analyzer.beat_tracker_id(), "dsp:1");
    // And it still analyzes.
    let mut analyzer = analyzer;
    let decoder = dj_analysis::decode::SymphoniaDecoder;
    assert!(decoder.handles_extension("mp3"));
    let id = dj_core::ids::TrackId(dj_core::ids::Digest::of_bytes(b"x"));
    let (a, _) = analyzer
        .analyze_file(&decoder, &mp3("mp3_source_124.vbr4.mp3"), id)
        .unwrap();
    assert_eq!(a.provenance.beat_tracker, "dsp:1");
    assert!(a.grid.is_some());
}
