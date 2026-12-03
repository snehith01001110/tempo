//! AN-02 and AN-04 against fixture truth: drops, builds and breakdowns, section labels, and
//! the hook, with and without vocal activity (ADR 0032).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_analysis::activity::{apply, from_stem_layer};
use dj_analysis::events::describe;
use dj_analysis::stem_layer::stem_layer;
use dj_core::analysis::{EventKind, SectionKind, TrackAnalysis};
use dj_core::config::{ActivityConfig, BeatTrackerChoice, EventsConfig};
use dj_core::stems::SeparatorGrade;
use dj_fixtures::{GroundTruth, Part, Rendered};

/// Section labels agree with the truth for at least this share of labelled sections (AN-02).
const ROLES_AGREE: f64 = 0.9;
/// Hook sections found with their start within a bar, at least (AN-04).
const HOOKS_FOUND: f64 = 0.9;

/// The fixtures events are checked on: all but the one-key-each suite (twelve bars of one
/// arrangement, no events).
fn fixtures() -> Vec<dj_fixtures::FixtureSpec> {
    dj_fixtures::catalog()
        .into_iter()
        .filter(|s| !s.name.starts_with("key_"))
        .collect()
}

/// Where drops land: the start of each section labelled a drop; in fixtures without labels, a
/// section with drums and a bassline after a body section (not the first) of at least four
/// bars with neither, the definition of a drop after a breakdown.
fn truth_drops(t: &GroundTruth) -> Vec<f64> {
    let labelled = t.sections.iter().any(|s| s.part.is_some());
    t.sections
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            if labelled {
                return s.part == Some(Part::Drop);
            }
            let Some(prev) = i.checked_sub(1).map(|p| &t.sections[p]) else {
                return false;
            };
            *i >= 2
                && s.has_beat
                && s.has_bassline
                && !prev.has_beat
                && !prev.has_bassline
                && prev.bars >= 4
        })
        .map(|(_, s)| s.start_s)
        .collect()
}

fn beat_period(t: &GroundTruth, at: f64) -> f64 {
    let i = t
        .beats
        .partition_point(|b| b.time_s <= at)
        .clamp(1, t.beats.len() - 1);
    t.beats[i].time_s - t.beats[i - 1].time_s
}

fn same_kind(kind: SectionKind, part: Part) -> bool {
    matches!(
        (kind, part),
        (SectionKind::Intro, Part::Intro)
            | (SectionKind::Verse, Part::Verse)
            | (SectionKind::Hook, Part::Hook)
            | (SectionKind::Bridge, Part::Bridge)
            | (SectionKind::Breakdown, Part::Breakdown)
            | (SectionKind::Build, Part::Build)
            | (SectionKind::Drop, Part::Drop)
            | (SectionKind::Outro, Part::Outro)
    )
}

/// The label of the analysed section that overlaps `[a, b)` most.
fn label_over(analysis: &TrackAnalysis, a: f64, b: f64) -> Option<SectionKind> {
    analysis
        .sections
        .iter()
        .max_by(|x, y| {
            let o = |s: &dj_core::analysis::Section| (s.end_s.min(b) - s.start_s.max(a)).max(0.0);
            o(x).total_cmp(&o(y))
        })
        .and_then(|s| s.label.map(|l| l.kind))
}

/// The analysis with vocal activity from the fixture's exact stems, labels and hook made again.
fn with_vocals(a: &TrackAnalysis, r: &Rendered) -> TrackAnalysis {
    let cfg = ActivityConfig::default();
    let mut out = a.clone();
    let Some(grid) = &a.grid else {
        return out;
    };
    let beats: Vec<f64> = grid.beats.iter().map(|b| b.time_s).collect();
    let layer = stem_layer(&r.stems, "exact:1", &beats).unwrap();
    let activity = from_stem_layer(&layer, SeparatorGrade::Playback, &beats, &cfg);
    apply(&mut out, &activity, &cfg);
    describe(&mut out, &EventsConfig::default());
    out
}

#[test]
fn events_labels_and_hooks_match_the_truth() {
    let with_models = support::models_dir().is_some();
    let mut analyzer = support::analyzer(with_models, BeatTrackerChoice::BeatThisSmall);
    let mut faults = Vec::new();
    let (mut drops, mut drops_found, mut false_drops, mut checked) = (0, 0, 0, 0);
    let (mut spans, mut spans_found) = (0, 0);
    let (mut sections, mut agree) = (0, 0);
    let (mut hooks, mut hooks_found, mut hooks_found_blind) = (0, 0, 0);
    let mut worst_drop_beats = 0.0f64;
    for spec in fixtures() {
        let r = dj_fixtures::render(&spec);
        let t = &r.truth;
        let a = support::analyze(&mut analyzer, &r);
        checked += 1;
        let bar_s = 240.0 / t.bpm;
        println!("== {}", spec.name);
        for e in &a.events {
            println!(
                "   {:?} bar {} +{} at {:.2}-{:.2} s, strength {:.1}",
                e.kind, e.start_bar, e.bars, e.start_s, e.end_s, e.strength
            );
        }

        // Drops: every true drop within a beat; anything else is a false drop.
        let truth = truth_drops(t);
        let found: Vec<f64> = a
            .events
            .iter()
            .filter(|e| e.kind == EventKind::Drop)
            .map(|e| e.start_s)
            .collect();
        for &d in &truth {
            drops += 1;
            let p = beat_period(t, d);
            let near = found
                .iter()
                .map(|f| (f - d).abs() / p)
                .fold(f64::INFINITY, f64::min);
            if near <= 1.0 {
                drops_found += 1;
                worst_drop_beats = worst_drop_beats.max(near);
            } else {
                faults.push(format!("{}: drop at {d:.2} s not found", spec.name));
            }
        }
        for &f in &found {
            if !truth
                .iter()
                .any(|d| (f - d).abs() <= beat_period(t, *d) + 1e-6)
            {
                false_drops += 1;
                println!("   false drop at {f:.2} s");
            }
        }

        // Builds and breakdowns where the truth labels them: within a bar at both ends.
        for (part, kind) in [
            (Part::Breakdown, EventKind::Breakdown),
            (Part::Build, EventKind::Build),
        ] {
            for s in t.sections.iter().filter(|s| s.part == Some(part)) {
                spans += 1;
                let ok = a.events.iter().any(|e| {
                    e.kind == kind
                        && (e.start_s - s.start_s).abs() <= bar_s + 1e-6
                        && (e.end_s - s.end_s).abs() <= bar_s + 1e-6
                });
                if ok {
                    spans_found += 1;
                } else {
                    faults.push(format!(
                        "{}: {part:?} {:.2}-{:.2} s not found",
                        spec.name, s.start_s, s.end_s
                    ));
                }
            }
        }

        // Section labels, where the truth has them (with vocal activity, as a set plays them).
        let voiced = with_vocals(&a, &r);
        for s in t.sections.iter() {
            let Some(part) = s.part else { continue };
            sections += 1;
            let got = label_over(&voiced, s.start_s, s.end_s);
            if got.is_some_and(|k| same_kind(k, part)) {
                agree += 1;
            } else {
                println!(
                    "   section {}+{} {part:?} labelled {got:?}",
                    s.start_bar, s.bars
                );
            }
        }

        // Hooks: each hook section an occurrence, with vocals; without, reported.
        let labelled = t.sections.iter().any(|s| s.part.is_some());
        if labelled {
            let truth_hooks: Vec<f64> = t
                .sections
                .iter()
                .filter(|s| s.part == Some(Part::Hook))
                .map(|s| s.start_s)
                .collect();
            let starts = |x: &TrackAnalysis| -> Vec<f64> {
                x.hook
                    .as_ref()
                    .map(|h| h.occurrences.iter().map(|o| o.start_s).collect())
                    .unwrap_or_default()
            };
            let (with, blind) = (starts(&voiced), starts(&a));
            println!(
                "   hook with vocals {:?}, without {:?}, truth {:?}",
                with.iter()
                    .map(|x| (x * 10.0).round() / 10.0)
                    .collect::<Vec<_>>(),
                blind
                    .iter()
                    .map(|x| (x * 10.0).round() / 10.0)
                    .collect::<Vec<_>>(),
                truth_hooks
                    .iter()
                    .map(|x| (x * 10.0).round() / 10.0)
                    .collect::<Vec<_>>()
            );
            if truth_hooks.is_empty() && voiced.hook.is_some() {
                faults.push(format!("{}: a hook where the song has none", spec.name));
            }
            for h in &truth_hooks {
                hooks += 1;
                let near = |v: &[f64]| v.iter().any(|o| (o - h).abs() <= bar_s + 1e-6);
                hooks_found += usize::from(near(&with));
                hooks_found_blind += usize::from(near(&blind));
            }
        }
    }
    let share = |a: usize, b: usize| a as f64 / b.max(1) as f64;
    println!(
        "drops {drops_found}/{drops} (worst {worst_drop_beats:.2} beats), false drops {false_drops} \
         in {checked} fixtures; builds and breakdowns {spans_found}/{spans}; labels {agree}/{sections} \
         = {:.1} %; hooks with vocals {hooks_found}/{hooks} = {:.1} %, without {hooks_found_blind}/{hooks} \
         = {:.1} %",
        100.0 * share(agree, sections),
        100.0 * share(hooks_found, hooks),
        100.0 * share(hooks_found_blind, hooks)
    );
    assert!(drops > 0 && spans > 0 && sections > 0 && hooks > 0);
    if false_drops * 10 > checked {
        faults.push(format!("{false_drops} false drops in {checked} fixtures"));
    }
    if share(agree, sections) < ROLES_AGREE {
        faults.push(format!("labels agree {agree}/{sections}"));
    }
    if share(hooks_found, hooks) < HOOKS_FOUND {
        faults.push(format!("hooks found {hooks_found}/{hooks}"));
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
