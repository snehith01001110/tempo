//! Variety and pacing (TX-03, ADR 0033): what was just played is part of the cost.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::BTreeSet;

use dj_core::config::Config;
use dj_planner::{Planner, SetPlan};
use support::*;

/// Eight songs 10 % or more apart in tempo: nothing blends, every pair can echo out or cut,
/// some can filter-fade across a beatless intro.
fn library() -> Vec<Synth> {
    [92.0, 102.0, 113.0, 125.0, 138.0, 152.0, 168.0, 185.0]
        .iter()
        .enumerate()
        .map(|(i, &bpm)| {
            let mut s = Synth::club(&format!("s{i}"), bpm, 9, true, 0.5);
            s.beatless_intro = i % 3 == 1;
            s
        })
        .collect()
}

fn plan(cfg: &Config) -> SetPlan {
    let tracks = library().iter().map(plan_track).collect();
    Planner::new(tracks, cfg).plan_set(None, &[]).unwrap()
}

/// Variety switched off: the costs of TX-02.
fn without_variety() -> Config {
    let mut cfg = config();
    let v = &mut cfg.planner.variety;
    v.family_penalty = 0.0;
    v.run_penalty = 0.0;
    v.variant_margin = 0.0;
    v.moment_over_budget_cost = 0.0;
    v.wow_weight = 0.0;
    v.choice_margin = 0.0;
    cfg
}

fn families(plan: &SetPlan) -> Vec<&'static str> {
    plan.steps
        .iter()
        .map(|s| s.transition.template.name())
        .collect()
}

fn runs(f: &[&str]) -> usize {
    f.windows(3)
        .filter(|w| w[0] == w[1] && w[1] == w[2])
        .count()
}

#[test]
fn a_set_does_not_repeat_itself_where_the_songs_allow_another_move() {
    let plain = plan(&without_variety());
    let varied = plan(&config());
    let (fp, fv) = (families(&plain), families(&varied));
    // Without variety one family carries the set; with it no family plays three times in a
    // row and more families are heard.
    assert!(runs(&fp) > 0, "{fp:?}");
    assert_eq!(runs(&fv), 0, "{fv:?}");
    let distinct = |f: &[&str]| f.iter().collect::<BTreeSet<_>>().len();
    assert!(distinct(&fv) > distinct(&fp), "{fp:?} {fv:?}");
    // The same variant never twice in a row.
    for w in varied.steps.windows(2) {
        assert_ne!(w[0].transition.variant(), w[1].transition.variant());
    }
    // Each step's variety part is in its cost.
    for s in &varied.steps {
        assert!((s.parts.total() - s.cost).abs() < 1e-9);
    }
}

#[test]
fn moments_keep_to_their_budget() {
    let mut cfg = config();
    // Cuts cheap enough to win every time without a budget.
    cfg.planner.templates.cut_on_one.base = 0.0;
    let varied = plan(&cfg);
    let window = cfg.planner.variety.moment_window as usize;
    let budget = (cfg.planner.variety.moment_max_share * window as f64).floor() as usize;
    let moments: Vec<bool> = varied
        .steps
        .iter()
        .map(|s| s.transition.declarations().moment)
        .collect();
    for w in moments.windows(window) {
        assert!(w.iter().filter(|m| **m).count() <= budget, "{moments:?}");
    }
    assert!(moments.iter().any(|m| *m), "{moments:?}");
}
