//! The decision trace (HU-04): a step's cost by part, the shortlist it was chosen from, and the
//! cheapest option of each technique. Exposing them must not change what is planned.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_planner::{Planner, SetState, Step};
use support::*;

fn synths() -> Vec<Synth> {
    let mut v = vec![
        Synth::club("a", 124.0, 9, true, 0.5),
        Synth::club("b", 125.0, 4, true, 0.55),
        Synth::club("c", 126.0, 0, false, 0.6),
        Synth::club("d", 122.0, 2, true, 0.45),
        Synth::club("e", 128.0, 7, false, 0.7),
        Synth::club("f", 100.0, 5, true, 0.4),
        Synth::club("g", 174.0, 11, true, 0.8),
    ];
    v[5].beatless_intro = true;
    v[6].meter_confidence = 0.2;
    v
}

fn planner() -> Planner {
    Planner::new(synths().iter().map(plan_track).collect(), &config())
}

fn assert_sums(step: &Step) {
    let total = step.parts.total();
    assert!(
        (total - step.cost).abs() < 1e-9,
        "parts {:?} sum to {total}, cost {}",
        step.parts,
        step.cost
    );
}

fn state(history: Vec<dj_core::ids::TrackId>) -> SetState {
    SetState {
        history,
        current_pitch: 0,
        current_free_from_s: 0.0,
        set_length: 7,
        recent: Vec::new(),
        seed: 0,
    }
}

#[test]
fn parts_sum_to_the_cost_for_every_pair() {
    let p = planner();
    let names: Vec<String> = synths().iter().map(|s| s.name.clone()).collect();
    for a in &names {
        for b in &names {
            if a == b {
                continue;
            }
            let st = state(vec![id(a)]);
            let step = p.transition(&st, id(b), false).unwrap();
            assert_sums(&step);
            for option in p.techniques(&st, id(b)).unwrap() {
                assert_sums(&option);
            }
            // Skip steps too.
            if let Ok(step) = p.skip(&st, (30.0, 90.0), &[id(b)], false) {
                assert_sums(&step);
            }
        }
    }
}

#[test]
fn the_shortlist_holds_the_choice_and_is_deterministic() {
    let p = planner();
    let mut plan = p.begin(Some(id("a"))).unwrap();
    for _ in 0..4 {
        let mut history = vec![plan.first];
        history.extend(plan.steps.iter().map(|s| s.track));
        let last = plan.steps.last();
        let st = SetState {
            history,
            current_pitch: last.map_or(0, |s| s.transition.pitch_shift_semitones),
            current_free_from_s: last.map_or(0.0, |s| s.free_from_s),
            set_length: 7,
            recent: plan
                .steps
                .iter()
                .map(|s| dj_planner::RecentTechnique::of(&s.transition))
                .collect(),
            seed: dj_planner::seed_of(plan.first),
        };
        let Some((step, list)) = p.next_traced(&st) else {
            break;
        };
        assert_eq!(Some(step.clone()), p.next(&st), "the trace changes nothing");
        assert_sums(&step);
        let chosen: Vec<_> = list.entries.iter().filter(|e| e.chosen).collect();
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].step, step);
        assert!(list.entries.len() <= 7);
        for w in list.entries.windows(2) {
            if !w[1].chosen {
                assert!(w[0].step.cost <= w[1].step.cost);
            }
        }
        for e in &list.entries {
            assert_sums(&e.step);
        }
        let again = planner().next_traced(&st).unwrap();
        assert_eq!(again.1, list, "same inputs, same shortlist");
        println!(
            "next {:?} rank {} of {}: {:?}",
            step.transition.template,
            list.chosen_rank,
            list.entries.len(),
            step.parts
        );
        plan.steps.push(step);
    }
}

#[test]
fn every_technique_the_pair_allows_is_listed_once() {
    let p = planner();
    let st = state(vec![id("a")]);
    let options = p.techniques(&st, id("b")).unwrap();
    let best = p.transition(&st, id("b"), false).unwrap();
    assert_eq!(options[0].transition, best.transition, "cheapest first");
    let mut kinds: Vec<_> = options.iter().map(|o| o.transition.template).collect();
    let n = kinds.len();
    kinds.dedup();
    assert_eq!(kinds.len(), n);
    assert!(n >= 3, "{kinds:?}");
}
