//! AN-03: vocal lines from the stems activity source, on every fixture that sings, through the
//! fixture's exact stems: every line's start and end within one beat of the truth.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_analysis::activity::{apply, from_mix_map, from_stem_layer};
use dj_analysis::stem_layer::stem_layer;
use dj_core::config::{ActivityConfig, BeatTrackerChoice};
use dj_core::stems::SeparatorGrade;
use dj_fixtures::{catalog, render};

#[test]
fn vocal_lines_from_the_exact_vocal_stem_are_within_a_beat_of_truth() {
    let cfg = ActivityConfig::default();
    let (mut fixtures, mut lines, mut worst_beats) = (0, 0, 0.0f64);
    let mut faults = Vec::new();
    for spec in catalog() {
        let r = render(&spec);
        let truth = &r.truth;
        let beats: Vec<f64> = truth.beats.iter().map(|b| b.time_s).collect();
        let layer = stem_layer(&r.stems, "exact:1", &beats).unwrap();
        let a = from_stem_layer(&layer, SeparatorGrade::Playback, &beats, &cfg);
        let found = a.vocal_lines.unwrap();
        if truth.vocal_lines.is_empty() {
            if !found.is_empty() {
                faults.push(format!("{}: {} lines, none sung", spec.name, found.len()));
            }
            continue;
        }
        fixtures += 1;
        if found.len() != truth.vocal_lines.len() {
            faults.push(format!(
                "{}: {} lines found, {} sung",
                spec.name,
                found.len(),
                truth.vocal_lines.len()
            ));
            continue;
        }
        for (f, t) in found.iter().zip(&truth.vocal_lines) {
            lines += 1;
            // The beat period where the line starts and ends.
            let period = |s: f64| {
                let i = beats.partition_point(|b| *b <= s).clamp(1, beats.len() - 1);
                beats[i] - beats[i - 1]
            };
            let ds = (f.start_s - t.start_s).abs() / period(t.start_s);
            let de = (f.end_s - t.end_s).abs() / period(t.end_s);
            worst_beats = worst_beats.max(ds).max(de);
            if ds > 1.0 || de > 1.0 {
                faults.push(format!(
                    "{}: line {:.2}-{:.2} s found as {:.2}-{:.2} s",
                    spec.name, t.start_s, t.end_s, f.start_s, f.end_s
                ));
            }
        }
    }
    println!(
        "{fixtures} fixtures that sing, {lines} lines matched, worst edge {worst_beats:.2} beats"
    );
    assert!(fixtures > 0);
    assert!(faults.is_empty(), "{faults:#?}");
}

/// The analysis takes what the source knows: from the exact stems, sung sections have vocal
/// activity and silent ones none, and mix points say where lines are; from our own split,
/// vocal fields stay unknown.
#[test]
fn activity_fills_sections_and_mix_points_and_our_split_leaves_vocals_unknown() {
    let cfg = ActivityConfig::default();
    let spec = catalog()
        .into_iter()
        .find(|s| s.name == "edm_drop_128")
        .unwrap();
    let r = render(&spec);
    let mut analyzer = support::analyzer(false, BeatTrackerChoice::Dsp);
    let analysis = support::analyze(&mut analyzer, &r);
    let beats: Vec<f64> = analysis
        .grid
        .as_ref()
        .unwrap()
        .beats
        .iter()
        .map(|b| b.time_s)
        .collect();

    let mut own = analysis.clone();
    let split = from_mix_map(own.mix_map.as_ref().unwrap(), &cfg);
    apply(&mut own, &split, &cfg);
    assert!(own.sections.iter().all(|s| s.vocal_activity.is_none()));
    assert!(
        own.mix_map
            .as_ref()
            .unwrap()
            .points
            .iter()
            .all(|p| p.vocal.is_none())
    );
    assert_eq!(
        own.sections, analysis.sections,
        "our split changes no section"
    );

    let layer = stem_layer(&r.stems, "exact:1", &beats).unwrap();
    let a = from_stem_layer(&layer, SeparatorGrade::Playback, &beats, &cfg);
    let mut with = analysis.clone();
    apply(&mut with, &a, &cfg);
    let sung = |t: f64| {
        r.truth
            .vocal_lines
            .iter()
            .any(|l| l.start_s <= t && t < l.end_s)
    };
    for s in &with.sections {
        let v = s.vocal_activity.unwrap();
        let mid = 0.5 * (s.start_s + s.end_s);
        let any_sung = r
            .truth
            .vocal_lines
            .iter()
            .any(|l| l.start_s < s.end_s && l.end_s > s.start_s);
        println!(
            "section {:.1}-{:.1} s: vocal activity {v:.2}",
            s.start_s, s.end_s
        );
        if !any_sung {
            assert!(v < 0.05, "silent section {mid:.1} s reads {v}");
        }
    }
    let points = &with.mix_map.as_ref().unwrap().points;
    assert!(points.iter().all(|p| p.vocal.is_some()));
    for p in points {
        let pv = p.vocal.as_ref().unwrap();
        // A point 50 ms in, to stay off a line's exact edge.
        assert_eq!(
            pv.inside_line,
            sung(p.time_s + 0.05),
            "point at {:.2} s",
            p.time_s
        );
    }
    assert!(points.iter().any(|p| p.vocal.as_ref().unwrap().just_ended));
    assert!(
        points
            .iter()
            .any(|p| p.vocal.as_ref().unwrap().starts_within_beats.is_some())
    );
}
