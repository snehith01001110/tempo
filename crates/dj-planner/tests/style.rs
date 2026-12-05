//! The style value and the song choice (TX-10, ADR 0036): deterministic for a library, seed,
//! style and history; no song twice; what the style moves.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::{BTreeSet, HashMap};

use dj_core::config::{Config, EnergyConfig};
use dj_core::transition::TemplateKind;
use dj_planner::{Planner, SetPlan};
use proptest::prelude::*;
use support::*;

const BPMS: [f64; 8] = [85.0, 120.0, 124.0, 126.0, 128.0, 132.0, 140.0, 174.0];

prop_compose! {
    fn synth(i: usize)(
        bpm in prop::sample::select(BPMS.to_vec()),
        tonic in prop::sample::select(vec![9i32, 4, 2, 0, 7]),
        minor in prop::bool::weighted(0.7),
        energy in 0.2f32..1.0,
        beatless_intro in prop::bool::weighted(0.3),
    ) -> Synth {
        let mut s = Synth::club(&format!("t{i}"), bpm, tonic, minor, energy);
        s.beatless_intro = beatless_intro;
        s
    }
}

fn library() -> impl Strategy<Value = Vec<Synth>> {
    (4usize..9).prop_flat_map(|n| (0..n).map(synth).collect::<Vec<_>>())
}

fn at_style(style: f64) -> Config {
    let mut cfg = config();
    cfg.planner.variety.style = style;
    cfg
}

fn plan(lib: &[Synth], cfg: &Config) -> SetPlan {
    let tracks = lib.iter().map(plan_track).collect();
    Planner::new(tracks, cfg).plan_set(None, &[]).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// For one library, seed and style the set is always the same, whatever order the tracks
    /// come in and whatever style the planner played at before; no song plays twice (a tease
    /// is a clip inside a transition, never a step of its own).
    #[test]
    fn sets_are_deterministic_and_never_repeat_a_song(
        lib in library(),
        style in prop::sample::select(vec![0.0f64, 0.5, 1.0]),
    ) {
        let cfg = at_style(style);
        let first = plan(&lib, &cfg);
        let mut reversed = lib.clone();
        reversed.reverse();
        prop_assert_eq!(&first, &plan(&reversed, &cfg));

        // The same style reached through another: the same set.
        let tracks: Vec<_> = lib.iter().map(plan_track).collect();
        let mut planner = Planner::new(tracks, &at_style(1.0 - style));
        planner.set_style(style);
        prop_assert_eq!(&first, &planner.plan_set(None, &[]).unwrap());

        let order = first.order();
        let distinct: BTreeSet<_> = order.iter().collect();
        prop_assert_eq!(distinct.len(), order.len(), "a song played twice");
        prop_assert_eq!(order.len(), lib.len());
        for s in &first.steps {
            let min = cfg.planner.templates.get(s.transition.template).min_style;
            prop_assert!(style + 1e-9 >= min, "{:?} at style {}", s.transition.template, style);
            // A step's parts still add up to its cost.
            prop_assert!((s.parts.total() - s.cost).abs() < 1e-6);
        }
    }
}

/// The families a regular set leaves out are never offered below their style, whichever pair.
#[test]
fn a_regular_set_offers_no_reset_roll_or_double_drop() {
    let lib: Vec<Synth> = [96.0, 124.0, 128.0, 150.0]
        .iter()
        .enumerate()
        .map(|(i, &bpm)| Synth::club(&format!("s{i}"), bpm, 9, true, 0.3 + 0.2 * i as f32))
        .collect();
    let refused = [
        TemplateKind::Reset,
        TemplateKind::RollDrop,
        TemplateKind::DoubleDrop,
    ];
    for style in [0.0, 0.2] {
        let cfg = at_style(style);
        let planner = Planner::new(lib.iter().map(plan_track).collect(), &cfg);
        for a in &lib {
            for b in &lib {
                if a.name == b.name {
                    continue;
                }
                let state = dj_planner::SetState {
                    history: vec![id(&a.name)],
                    current_pitch: 0,
                    current_free_from_s: 0.0,
                    set_length: lib.len(),
                    recent: Vec::new(),
                    seed: 1,
                };
                for step in planner.techniques(&state, id(&b.name)).unwrap() {
                    assert!(
                        !refused.contains(&step.transition.template),
                        "{:?} offered at style {style}",
                        step.transition.template
                    );
                }
            }
        }
    }
}

/// What the style moves, through `PlannerConfig::styled`: nothing at 0.5, the written ends
/// at 0 and 1, and a moment budget whose window holds at least one moment.
#[test]
fn the_style_moves_what_it_names() {
    let cfg = config().planner;
    assert_eq!(cfg.styled(), cfg, "style 0.5 changes nothing");
    let mut regular = cfg.clone();
    regular.variety.style = 0.0;
    let regular = regular.styled();
    let mut funky = cfg.clone();
    funky.variety.style = 1.0;
    let funky = funky.styled();
    let st = &cfg.style;
    assert_eq!(regular.points.min_play_s, st.min_play_s[0]);
    assert_eq!(funky.points.min_play_s, st.min_play_s[1]);
    assert!(regular.points.min_play_s > cfg.points.min_play_s);
    assert!(funky.points.min_play_s < cfg.points.min_play_s);
    assert!(regular.points.hooks_heard > funky.points.hooks_heard);
    assert!(regular.variety.moment_max_share < cfg.variety.moment_max_share);
    assert!(funky.variety.moment_max_share > cfg.variety.moment_max_share);
    // One moment in eight at style 0: the window grows to hold it.
    assert_eq!(regular.variety.moment_window, 8);
    assert!(funky.key.max_pitch_shift_semitones > regular.key.max_pitch_shift_semitones);
    assert!(funky.energy.wave_height > regular.energy.wave_height);
    assert!(funky.energy.wave_songs < regular.energy.wave_songs);
    assert_eq!(regular.variety.stems_bonus, 0.0);
    assert_eq!(regular.mashup.partner_bonus, 0.0);
    // Halfway between 0.5 and 1.
    let mut quarter = cfg.clone();
    quarter.variety.style = 0.75;
    let q = quarter.styled();
    let mid = 0.5 * (cfg.points.min_play_s + st.min_play_s[1]);
    assert!((q.points.min_play_s - mid).abs() < 1e-9);
}

/// The waves: a trough at a wave's start, the peak half a wave later, the same every wave.
#[test]
fn energy_moves_in_waves() {
    let e = EnergyConfig {
        wave_songs: 4.0,
        wave_height: 0.1,
        ..EnergyConfig::default()
    };
    assert!((e.wave(0) + 0.1).abs() < 1e-9);
    assert!((e.wave(2) - 0.1).abs() < 1e-9);
    assert!((e.wave(5) - e.wave(1)).abs() < 1e-9);
    let flat = EnergyConfig {
        wave_height: 0.0,
        ..EnergyConfig::default()
    };
    assert_eq!(flat.wave(3), 0.0);
    for p in 0..20 {
        let t = e.target_at(p, 20);
        assert!((0.0..=1.0).contains(&t));
    }
}

/// The median share of a song played between its arrival and departure pivots.
fn song_share(plan: &SetPlan, lib: &HashMap<dj_core::ids::TrackId, Synth>) -> f64 {
    let mut shares: Vec<f64> = plan
        .steps
        .windows(2)
        .map(|w| {
            let s = &lib[&w[1].transition.outgoing];
            let a = analysis(s);
            let span = a.bounds.end_s - a.bounds.start_s;
            (w[1].transition.outgoing_s - w[0].transition.incoming_s) / span
        })
        .collect();
    shares.sort_by(f64::total_cmp);
    shares[shares.len() / 2]
}

/// A regular set plays more of each song than a funky one.
#[test]
fn songs_play_longer_at_a_regular_style() {
    let lib: Vec<Synth> = (0..8)
        .map(|i| {
            let mut s = Synth::club(&format!("s{i}"), 124.0 + i as f64, 9, true, 0.5);
            s.body_bars = 96;
            s
        })
        .collect();
    let by_id: HashMap<_, _> = lib.iter().map(|s| (id(&s.name), s.clone())).collect();
    // With mix maps, as the analysis makes them (exits are chosen from their points).
    let tracks: Vec<dj_planner::PlanTrack> = lib
        .iter()
        .map(|s| {
            let mut t = plan_track(s);
            let mut a = analysis(s);
            with_mix_map(&mut a);
            t.analysis = Some(std::sync::Arc::new(a));
            t
        })
        .collect();
    let set = |style: f64| {
        Planner::new(tracks.clone(), &at_style(style))
            .plan_set(None, &[])
            .unwrap()
    };
    let regular = song_share(&set(0.0), &by_id);
    let funky = song_share(&set(1.0), &by_id);
    assert!(
        regular > funky,
        "share played: {regular:.2} at style 0, {funky:.2} at style 1"
    );
}
