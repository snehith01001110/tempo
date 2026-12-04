//! Leaving and entering like a DJ (TX-05, ADR 0050): exits after the hook, never inside a vocal
//! line unless the family echoes it out; a cut straight onto a drop; and songs the rules cannot
//! read are left and entered as before.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Arc;

use dj_core::analysis::{BarSpan, EventKind, Hook, MusicalEvent, TrackAnalysis};
use dj_core::config::Config;
use dj_core::transition::TemplateKind;
use dj_planner::{PlanTrack, Planner, SetState, Step};
use support::*;

const BPM: f64 = 124.0;

fn beat_s() -> f64 {
    60.0 / BPM
}

/// The synthetic track's analysis, with a mix map.
fn mapped(s: &Synth) -> TrackAnalysis {
    let mut a = analysis(s);
    with_mix_map(&mut a);
    a
}

fn track(a: TrackAnalysis, lines: Option<Vec<(f64, f64)>>) -> PlanTrack {
    PlanTrack {
        id: a.track_id,
        duration_s: a.duration_s,
        has_stems: false,
        vocal_lines: lines.map(Into::into),
        analysis: Some(Arc::new(a)),
    }
}

fn bar_time(a: &TrackAnalysis, bar: i32) -> f64 {
    a.grid.as_ref().unwrap().bar_start_s(bar).unwrap()
}

fn span(a: &TrackAnalysis, first: i32, bars: u32) -> BarSpan {
    BarSpan {
        start_bar: first,
        bars,
        start_s: bar_time(a, first),
        end_s: bar_time(a, first + bars as i32),
    }
}

fn state(from: &str) -> SetState {
    SetState {
        history: vec![id(from)],
        current_pitch: 0,
        current_free_from_s: 0.0,
        set_length: 2,
        recent: Vec::new(),
        seed: 0,
    }
}

/// The cheapest option of every family from a into b.
fn options(planner: &Planner) -> Vec<Step> {
    planner.techniques(&state("a"), id("b")).unwrap()
}

/// b: the same tempo and key as a, nothing for the rules to read.
fn plain_b() -> PlanTrack {
    track(mapped(&Synth::club("b", BPM, 9, true, 0.6)), None)
}

/// a: 16 bars of intro, a low half (bars 17 to 40), a high half (41 to 64), 16 bars of outro.
fn club_a() -> TrackAnalysis {
    mapped(&Synth::club("a", BPM, 9, true, 0.5))
}

fn with_points(enabled: bool) -> Config {
    let mut cfg = config();
    cfg.planner.points.enabled = enabled;
    cfg
}

#[test]
fn an_exit_lands_after_the_hook_has_played_twice() {
    let mut a = club_a();
    // The second hook ends on bar 65, later than where a is left without the rule.
    let hooks = vec![span(&a, 33, 8), span(&a, 57, 8)];
    let second_end = hooks[1].end_s;
    a.hook = Some(Hook {
        group: 1,
        strongest: hooks[0],
        occurrences: hooks,
        score: 1.0,
        vocals_known: false,
    });
    let tracks = vec![track(a.clone(), None), plain_b()];
    let planner = Planner::new(tracks.clone(), &config());
    let got = options(&planner);
    assert!(!got.is_empty());
    for s in &got {
        assert!(
            s.transition.outgoing_s >= second_end - 1e-6,
            "{} leaves at {:.1} s, before the second hook ends at {second_end:.1} s",
            s.transition.variant(),
            s.transition.outgoing_s
        );
    }
    // Without the rules, a leaves from half its length, before the second hook has ended.
    let before = options(&Planner::new(tracks, &with_points(false)));
    assert!(
        before
            .iter()
            .any(|s| s.transition.outgoing_s < second_end - 1e-6),
        "the rule changed nothing: {:?}",
        before
            .iter()
            .map(|s| s.transition.outgoing_s)
            .collect::<Vec<_>>()
    );
}

/// Lines from two bars into each eight-bar phrase of a's body (and the first of its outro) to a
/// beat before the next: every phrase start comes just after a line, every half phrase is inside one.
fn sung(a: &TrackAnalysis) -> Vec<(f64, f64)> {
    (0..7)
        .map(|k| 17 + 8 * k)
        .map(|p| (bar_time(a, p + 2), bar_time(a, p + 8) - beat_s()))
        .collect()
}

#[test]
fn no_exit_is_inside_a_vocal_line_unless_it_echoes_out() {
    let a = club_a();
    let lines = sung(&a);
    // b is known not to sing: only a's lines matter.
    let b = track(
        mapped(&Synth::club("b", BPM, 9, true, 0.6)),
        Some(Vec::new()),
    );
    let tracks = vec![track(a, Some(lines.clone())), b];
    let planner = Planner::new(tracks.clone(), &config());
    let got = options(&planner);
    assert!(got.len() >= 3, "{got:?}");
    for s in &got {
        let p = planner.predict(&s.transition).unwrap();
        assert_eq!(
            p.vocal_cut,
            Some(false),
            "{} leaves a mid-line",
            s.transition.variant()
        );
        if s.transition.template == TemplateKind::CutOnOne {
            // A cut stops a at its exit: no line sings in the beat before it.
            let stop =
                s.transition.outgoing_s - f64::from(s.transition.params.cut_gap_beats) * beat_s();
            assert!(
                !lines
                    .iter()
                    .any(|&(x, e)| x < stop - 1e-6 && e > stop - beat_s() + 1e-6),
                "the cut stops a inside a line at {stop:.2} s"
            );
        }
    }
    // Without the rules, something leaves a mid-line: the lines are what moved the exits.
    let off = Planner::new(tracks, &with_points(false));
    assert!(
        options(&off)
            .iter()
            .any(|s| off.predict(&s.transition).unwrap().vocal_cut == Some(true)),
        "nothing cut a line without the rules"
    );
}

#[test]
fn a_cut_enters_on_the_labelled_drop() {
    // b: a long low half (bars 17 to 64) and its drop on bar 65, past the first 40 % of b.
    let mut s = Synth::club("b", BPM, 9, true, 0.6);
    s.body_bars = 96;
    let mut b = mapped(&s);
    let drop = bar_time(&b, 65);
    b.events = vec![MusicalEvent {
        kind: EventKind::Drop,
        start_bar: 65,
        bars: 0,
        start_s: drop,
        end_s: drop,
        strength: 12.0,
    }];
    let tracks = vec![track(club_a(), None), track(b, None)];
    let planner = Planner::new(tracks, &config());
    let cut = options(&planner)
        .into_iter()
        .find(|s| s.transition.template == TemplateKind::CutOnOne)
        .expect("a cut from a into b");
    assert!(
        (cut.transition.incoming_s - drop).abs() < beat_s() / 2.0,
        "the cut enters b at {:.2} s, its drop is at {drop:.2} s",
        cut.transition.incoming_s
    );
    // Families that declare no moment keep to b's first 40 % (a cut and TX-09's moments may
    // enter on the drop).
    let (start, end) = (
        planner
            .track(id("b"))
            .unwrap()
            .analysis
            .as_ref()
            .unwrap()
            .bounds
            .start_s,
        planner.track(id("b")).unwrap().audible_end_s(),
    );
    for s in options(&planner) {
        if !s.transition.declarations().moment {
            assert!(s.transition.incoming_s <= start + 0.4 * (end - start) + 1e-6);
        }
    }
}

#[test]
fn songs_the_rules_cannot_read_are_left_and_entered_as_before() {
    // Mix maps, but no vocal lines, hooks or events: the set is the one without the rules.
    let tracks: Vec<PlanTrack> = [118.0, 122.0, 124.0, 126.0, 128.0, 140.0]
        .iter()
        .enumerate()
        .map(|(i, &bpm)| {
            let mut s = Synth::club(&format!("s{i}"), bpm, (i as i32 * 7) % 12, i % 2 == 0, 0.5);
            s.beatless_intro = i % 3 == 1;
            track(mapped(&s), None)
        })
        .collect();
    let with = Planner::new(tracks.clone(), &config())
        .plan_set(None, &[])
        .unwrap();
    let without = Planner::new(tracks, &with_points(false))
        .plan_set(None, &[])
        .unwrap();
    assert_eq!(with, without);
    assert!(!with.steps.is_empty());
}
