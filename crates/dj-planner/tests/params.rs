//! Techniques with parameters (TX-02, ADR 0033): each family's parameters reach the timeline.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dj_core::timeline::{AutomationLane, Clip, Timeline};
use dj_core::transition::{
    EchoParams, FilterParams, FilterSweep, SwapPoint, TemplateKind, TransitionSpec,
};
use dj_planner::{Planner, SetPlan, SetState, Step, compile};
use support::*;

/// a and b at one tempo; b with a beatless intro when `beatless` (for the filter fade).
fn planner_with(beatless: bool) -> Planner {
    let mut b = Synth::club("b", 124.0, 9, true, 0.55);
    b.beatless_intro = beatless;
    if !beatless {
        // No quiet intro: b carries the mix from its entry, so a blend swaps where it is told.
        b.intro_bars = 0;
        b.body_bars = 64;
        b.energy = 0.9;
    }
    let tracks = [Synth::club("a", 124.0, 9, true, 0.3), b];
    Planner::new(tracks.iter().map(plan_track).collect(), &config())
}

fn planner() -> Planner {
    planner_with(true)
}

/// The cheapest option of `family` from a into b.
fn option(planner: &Planner, family: TemplateKind) -> Step {
    let state = SetState {
        history: vec![id("a")],
        current_pitch: 0,
        current_free_from_s: 0.0,
        set_length: 2,
        recent: Vec::new(),
        seed: 0,
    };
    planner
        .techniques(&state, id("b"))
        .unwrap()
        .into_iter()
        .find(|s| s.transition.template == family)
        .unwrap_or_else(|| panic!("no {family:?} from a into b"))
}

/// Compiles a into b with `spec`.
fn timeline(planner: &Planner, step: &Step, spec: TransitionSpec) -> Timeline {
    let mut step = step.clone();
    step.transition = spec;
    let plan = SetPlan {
        first: id("a"),
        first_start_s: planner
            .track(id("a"))
            .unwrap()
            .analysis
            .as_ref()
            .unwrap()
            .bounds
            .start_s,
        fade_in_s: 0.0,
        steps: vec![step],
    };
    compile(planner, &plan, &config()).unwrap().timeline
}

fn clip(t: &Timeline, k: usize) -> &Clip {
    &t.clips[k]
}

/// First output sample from which `lane` stays at `value`.
fn settles_at(lane: &AutomationLane, value: f32) -> u64 {
    let last = lane
        .points
        .iter()
        .rposition(|p| (p.value - value).abs() > 1e-6);
    lane.points[last.map_or(0, |i| i + 1)].at
}

#[test]
fn a_blend_hands_the_bass_over_at_its_swap_point() {
    let p = planner_with(false);
    let step = option(&p, TemplateKind::BlendBassSwap);
    let mut spec = step.transition.clone();
    spec.length_beats = 32;
    spec.length_s = 32.0 * 60.0 / 124.0;
    let swaps: Vec<u64> = SwapPoint::ALL
        .iter()
        .map(|&s| {
            spec.params.bass_swap = Some(s);
            let t = timeline(&p, &step, spec.clone());
            let pivot = clip(&t, 1).warp.anchors[0].output_sample;
            settles_at(clip(&t, 0).lanes.eq_low.as_ref().unwrap(), 0.0) - pivot
        })
        .collect();
    assert!(swaps[0] < swaps[1] && swaps[1] < swaps[2], "{swaps:?}");
    // Never before a quarter, half and three quarters of the 32 beats (later only where b is
    // not yet loud enough to carry the mix), always inside the overlap.
    let beat = 48_000.0 * 60.0 / 124.0;
    for (swap, from) in swaps.iter().zip([8.0, 16.0, 24.0]) {
        let beats = *swap as f64 / beat;
        assert!(
            beats >= from - 0.01 && beats <= 32.01,
            "{beats} beats, from {from}"
        );
    }
}

#[test]
fn an_echo_out_plays_its_delay_feedback_and_tail() {
    let p = planner();
    let step = option(&p, TemplateKind::EchoOut);
    let beat = 48_000.0 * 60.0 / 124.0;
    for (delay_beats, tail_bars) in [(0.5, 1), (0.75, 2), (1.0, 1)] {
        let mut spec = step.transition.clone();
        let feedback = 0.6;
        spec.params.echo = Some(EchoParams {
            delay_beats,
            feedback,
            tail_bars,
            vocal_only: false,
        });
        let t = timeline(&p, &step, spec);
        let lanes = &clip(&t, 0).lanes;
        let delay = lanes.echo_delay_samples.as_ref().unwrap().points[0].value;
        assert!(
            (f64::from(delay) - delay_beats * beat).abs() < 1.0,
            "{delay}"
        );
        let fb = lanes.echo_feedback.as_ref().unwrap();
        assert_eq!(fb.points[0].value, feedback);
        // The feedback closes at the end of the tail: `tail_bars` bars after the pivot, where
        // A's dry signal stopped.
        let pivot = settles_at(lanes.gain.as_ref().unwrap(), 0.0) as f64;
        let closed = settles_at(fb, 0.0) as f64;
        let bars = (closed - pivot) / (4.0 * beat);
        assert!((bars - f64::from(tail_bars)).abs() < 0.01, "{bars} bars");
    }
}

#[test]
fn a_filter_fade_sweeps_the_song_it_names_with_its_resonance() {
    let p = planner();
    let step = option(&p, TemplateKind::FilterFade);
    for swept in FilterSweep::ALL {
        let mut spec = step.transition.clone();
        spec.params.filter = Some(FilterParams {
            swept,
            resonance: 1.4,
        });
        let t = timeline(&p, &step, spec);
        let (a, b) = (&clip(&t, 0).lanes, &clip(&t, 1).lanes);
        let a_swept = a.lpf_hz.is_some();
        let b_swept = b.hpf_hz.is_some();
        match swept {
            FilterSweep::Outgoing => assert!(a_swept && !b_swept),
            FilterSweep::Incoming => assert!(!a_swept && b_swept),
            FilterSweep::Both => assert!(a_swept && b_swept),
        }
        for (lanes, swept) in [(a, a_swept), (b, b_swept)] {
            let q = lanes.filter_q.as_ref().map(|l| l.points[0].value);
            assert_eq!(q, swept.then_some(1.4), "{swept:?}");
        }
    }
}

#[test]
fn a_cut_leaves_its_gap_before_the_one() {
    let p = planner();
    let step = option(&p, TemplateKind::CutOnOne);
    let beat = 48_000.0 * 60.0 / 124.0;
    let stops: Vec<f64> = [0, 1]
        .iter()
        .map(|&gap| {
            let mut spec = step.transition.clone();
            spec.params.cut_gap_beats = gap;
            let t = timeline(&p, &step, spec);
            let a_out = settles_at(clip(&t, 0).lanes.gain.as_ref().unwrap(), 0.0) as f64;
            let b_in = settles_at(clip(&t, 1).lanes.gain.as_ref().unwrap(), 1.0) as f64;
            (b_in - a_out) / beat
        })
        .collect();
    assert!(stops[0].abs() < 0.01, "{stops:?}");
    assert!((stops[1] - 1.0).abs() < 0.01, "{stops:?}");
}

#[test]
fn every_option_names_its_parameters_and_old_specs_load() {
    let p = planner();
    for family in [
        TemplateKind::BlendBassSwap,
        TemplateKind::EchoOut,
        TemplateKind::FilterFade,
    ] {
        let spec = option(&p, family).transition;
        let set = spec.params.bass_swap.is_some()
            || spec.params.echo.is_some()
            || spec.params.filter.is_some();
        assert!(set, "{family:?} chose no parameters");
        assert!(spec.variant().starts_with(family.name()));
    }
    // A spec written before TX-02 has no parameters: it loads, with the fixed values.
    let mut old = serde_json::to_value(option(&p, TemplateKind::EchoOut).transition).unwrap();
    old.as_object_mut().unwrap().remove("params");
    let spec: TransitionSpec = serde_json::from_value(old).unwrap();
    assert_eq!(spec.params, Default::default());
    assert!(TemplateKind::CutOnOne.declarations().moment);
    assert!(!TemplateKind::EchoOut.declarations().moment);
}
