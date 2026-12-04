//! M3 planner properties over random libraries of synthetic tracks.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::{BTreeSet, HashMap};

use dj_core::transition::{TemplateKind, TempoPlan};
use dj_planner::{Planner, RecentTechnique, Request, SetState, compile, seed_of};
use proptest::prelude::*;
use support::*;

const BPMS: [f64; 10] = [
    85.0, 120.0, 122.0, 124.0, 126.0, 128.0, 132.0, 140.0, 170.0, 174.0,
];
const ARTISTS: [&str; 3] = ["ann", "bo", "cy"];

prop_compose! {
    fn synth(i: usize)(
        bpm in prop::sample::select(BPMS.to_vec()),
        nudge in -0.02f64..0.02,
        // Mostly neighbouring keys, so synced blends are common and their rules get exercised.
        tonic in prop::sample::select(vec![9i32, 4, 2, 0, 7, 1]),
        minor in prop::bool::weighted(0.8),
        atonal in prop::bool::weighted(0.15),
        energy in 0.2f32..1.0,
        intro in prop::sample::select(vec![8u32, 16, 32]),
        body in prop::sample::select(vec![32u32, 48, 64]),
        outro in prop::sample::select(vec![8u32, 16, 32]),
        beatless_intro in prop::bool::weighted(0.2),
        stability in prop::sample::select(vec![0.95f32, 0.9, 0.5]),
        meter in prop::sample::select(vec![0.9f32, 0.7, 0.3]),
        artist in prop::option::weighted(0.5, prop::sample::select(ARTISTS.to_vec())),
        offset_s in prop::sample::select(vec![0.0f64, 0.004, 0.05, 1.5]),
    ) -> Synth {
        Synth {
            name: format!("t{i}"),
            bpm: bpm * (1.0 + nudge),
            key: (!atonal).then_some((tonic, minor)),
            key_confidence: 0.8,
            energy,
            intro_bars: intro,
            body_bars: body,
            outro_bars: outro,
            beatless_intro,
            grid_stability: stability,
            meter_confidence: meter,
            artist: artist.map(str::to_owned),
            offset_s,
        }
    }
}

fn library() -> impl Strategy<Value = Vec<Synth>> {
    (3usize..9).prop_flat_map(|n| (0..n).map(synth).collect::<Vec<_>>())
}

fn best_gap(a: f64, b: f64) -> f64 {
    [1.0, 2.0, 0.5]
        .iter()
        .map(|r| ((b / r) - a).abs() / a)
        .fold(f64::INFINITY, f64::min)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn full_sets_obey_the_mixing_rules(lib in library()) {
        let cfg = config();
        let tracks: Vec<_> = lib.iter().map(plan_track).collect();
        let by_id: HashMap<_, _> = lib.iter().map(|s| (id(&s.name), (s.clone(), analysis(s)))).collect();
        let planner = Planner::new(tracks.clone(), &cfg);
        let plan = planner.plan_set(None, &[]).unwrap();

        // Determinism: a fresh planner (tracks in another order) gives the same plan.
        let mut reversed = tracks.clone();
        reversed.reverse();
        let again = Planner::new(reversed, &cfg).plan_set(None, &[]).unwrap();
        prop_assert_eq!(&plan, &again);
        // The same history, recent techniques and seed give the same next step (TX-03): the
        // set rebuilt one step at a time is the same set.
        let mut state = SetState {
            history: vec![plan.first],
            current_pitch: 0,
            current_free_from_s: plan.first_start_s,
            set_length: lib.len(),
            recent: Vec::new(),
            seed: seed_of(plan.first),
        };
        for step in &plan.steps {
            let next = planner.next(&state);
            prop_assert_eq!(next.as_ref(), Some(step));
            state.history.push(step.track);
            state.current_pitch = step.transition.pitch_shift_semitones;
            state.current_free_from_s = step.free_from_s;
            state.recent.push(RecentTechnique::of(&step.transition));
        }

        // Every track exactly once.
        let order = plan.order();
        let unique: BTreeSet<_> = order.iter().collect();
        prop_assert_eq!(unique.len(), order.len());
        prop_assert_eq!(order.len(), lib.len());

        let compiled = compile(&planner, &plan, &cfg).unwrap();
        prop_assert_eq!(compiled.timeline.clips.len(), lib.len());
        let compiled_again = compile(&planner, &plan, &cfg).unwrap();
        prop_assert_eq!(&compiled, &compiled_again);

        // Warp maps strictly monotone; ratios within the configured bounds.
        for clip in &compiled.timeline.clips {
            for w in clip.warp.anchors.windows(2) {
                prop_assert!(w[1].output_sample > w[0].output_sample);
                prop_assert!(w[1].source_frame > w[0].source_frame);
            }
        }
        let limit = cfg.planner.tempo.sync_with_ramp_max + 1e-3;
        for r in ratios(&compiled.timeline) {
            prop_assert!((r - 1.0).abs() <= limit, "ratio {r}");
        }

        let tc = &cfg.planner.confidence;
        for step in &plan.steps {
            let spec = &step.transition;
            let (sa, aa) = &by_id[&spec.outgoing];
            let (sb, ab) = &by_id[&spec.incoming];
            let gap = best_gap(sa.bpm, sb.bpm);
            let trusted = |s: &Synth| {
                s.grid_stability >= tc.min_grid_stability_for_sync
                    && s.meter_confidence >= tc.min_meter_confidence_for_sync
            };
            if is_synced(spec) {
                // Synced transitions start on phrase boundaries of both tracks...
                prop_assert!(phrase_starts(aa).contains(&spec.outgoing_bar.unwrap()));
                prop_assert!(phrase_starts(ab).contains(&spec.incoming_bar.unwrap()));
                let synced_tempo = matches!(spec.tempo, TempoPlan::Synced { .. });
                prop_assert!(synced_tempo);
                // ...and only happen when tempo and analysis allow them.
                prop_assert!(gap <= cfg.planner.tempo.sync_with_ramp_max + 1e-9);
                prop_assert!(trusted(sa) && trusted(sb));
            } else {
                prop_assert_eq!(spec.tempo, TempoPlan::Native);
            }
            if spec.template == TemplateKind::CutOnOne {
                prop_assert!(sa.meter_confidence >= tc.min_meter_confidence_for_sync);
                prop_assert!(sb.meter_confidence >= tc.min_meter_confidence_for_sync);
            }
        }
    }

    #[test]
    fn play_soon_deadlines_and_play_next_are_always_met(
        lib in library(),
        at in 0usize..4,
        pick in any::<prop::sample::Index>(),
        within in 1u32..5,
        next in any::<bool>(),
    ) {
        let cfg = config();
        let tracks: Vec<_> = lib.iter().map(plan_track).collect();
        let planner = Planner::new(tracks, &cfg);
        let baseline = planner.plan_set(None, &[]).unwrap().order();
        let at = at.min(lib.len() - 2);
        // Request a track that has not played by then.
        let candidates: Vec<_> = baseline[at + 1..].to_vec();
        let target = candidates[pick.index(candidates.len())];
        let request = if next {
            Request::PlayNext(target)
        } else {
            Request::PlaySoon { track: target, within }
        };
        let plan = planner.plan_set(None, &[(at, request)]).unwrap();
        let order = plan.order();
        let pos = order.iter().position(|t| *t == target).unwrap();
        // Step `at` brings in order[at + 1].
        if next {
            prop_assert_eq!(pos, at + 1);
        } else {
            prop_assert!(pos <= at + within as usize, "at {at}, within {within}, landed {pos}");
        }
        let unique: BTreeSet<_> = order.iter().collect();
        prop_assert_eq!(unique.len(), lib.len());
        compile(&planner, &plan, &cfg).unwrap();
    }
}

#[test]
fn a_synced_pair_lands_every_beat_together() {
    let cfg = config();
    let a = Synth::club("a", 124.0, 9, true, 0.5);
    let b = Synth::club("b", 127.0, 4, true, 0.6);
    let planner = Planner::new(vec![plan_track(&a), plan_track(&b)], &cfg);
    let plan = planner.plan_set(Some(id("a")), &[]).unwrap();
    let spec = &plan.steps[0].transition;
    assert_eq!(spec.template, TemplateKind::BlendBassSwap, "{spec:?}");
    let compiled = compile(&planner, &plan, &cfg).unwrap();
    let sr = f64::from(cfg.engine.sample_rate_hz);
    let (ca, cb) = (&compiled.timeline.clips[0], &compiled.timeline.clips[1]);
    let (aa, ab) = (analysis(&a), analysis(&b));
    let (ga, gb) = (aa.grid.unwrap(), ab.grid.unwrap());
    let a0 = ga
        .beats
        .iter()
        .position(|x| x.bar == spec.outgoing_bar.unwrap() && x.beat_in_bar == 1)
        .unwrap();
    let b0 = gb
        .beats
        .iter()
        .position(|x| x.bar == spec.incoming_bar.unwrap() && x.beat_in_bar == 1)
        .unwrap();
    // Output time at which each track's beat plays (inverse warp).
    let out_of = |clip: &dj_core::timeline::Clip, src_s: f64| -> f64 {
        let s = src_s * sr;
        let w = clip
            .warp
            .anchors
            .windows(2)
            .find(|w| s >= w[0].source_frame && s <= w[1].source_frame)
            .unwrap();
        let x = (s - w[0].source_frame) / (w[1].source_frame - w[0].source_frame);
        w[0].output_sample as f64 + x * (w[1].output_sample - w[0].output_sample) as f64
    };
    let mut worst = 0.0f64;
    for m in 0..spec.length_beats as usize {
        let ta = out_of(ca, ga.beats[a0 + m].time_s);
        let tb = out_of(cb, gb.beats[b0 + m].time_s);
        worst = worst.max((ta - tb).abs());
    }
    assert!(worst <= 1.0, "beats {worst} samples apart");
    // Outside the ramp both play natively: A before, B after.
    let rs = ratios(&dj_core::timeline::Timeline {
        clips: vec![cb.clone()],
        ..compiled.timeline.clone()
    });
    assert_eq!(*rs.last().unwrap(), 1.0);
    assert_eq!(
        ratios(&dj_core::timeline::Timeline {
            clips: vec![ca.clone()],
            ..compiled.timeline.clone()
        })[0],
        1.0
    );
}

#[test]
fn half_time_pairs_sync_two_beats_to_one() {
    let cfg = config();
    let a = Synth::club("a", 85.0, 9, true, 0.5);
    let b = Synth::club("b", 172.0, 9, true, 0.6);
    let planner = Planner::new(vec![plan_track(&a), plan_track(&b)], &cfg);
    let plan = planner.plan_set(Some(id("a")), &[]).unwrap();
    let spec = &plan.steps[0].transition;
    assert!(spec.template.is_synced(), "{spec:?}");
    match spec.tempo {
        TempoPlan::Synced { beats_ratio, .. } => assert_eq!(beats_ratio, 2.0),
        TempoPlan::Native => panic!("not synced"),
    }
    let compiled = compile(&planner, &plan, &cfg).unwrap();
    for r in ratios(&compiled.timeline) {
        assert!((r - 1.0).abs() < 0.02, "{r}");
    }
}

#[test]
fn distant_tempos_use_an_unsynced_template() {
    let cfg = config();
    let a = Synth::club("a", 124.0, 9, true, 0.5);
    let b = Synth::club("b", 100.0, 9, true, 0.6);
    let planner = Planner::new(vec![plan_track(&a), plan_track(&b)], &cfg);
    let plan = planner.plan_set(Some(id("a")), &[]).unwrap();
    let spec = &plan.steps[0].transition;
    assert!(!spec.template.is_synced());
    assert_eq!(spec.template, TemplateKind::EchoOut, "{spec:?}");
    compile(&planner, &plan, &cfg).unwrap();
}

#[test]
fn each_situation_gets_the_template_built_for_it() {
    let cfg = config();
    let pick = |a: Synth, b: Synth| {
        let planner = Planner::new(vec![plan_track(&a), plan_track(&b)], &cfg);
        let plan = planner.plan_set(Some(id(&a.name)), &[]).unwrap();
        compile(&planner, &plan, &cfg).unwrap();
        plan.steps[0].transition.clone()
    };
    let base = |name: &str, bpm| Synth::club(name, bpm, 9, true, 0.5);
    // Close tempos, same key: the long blend.
    assert_eq!(
        pick(base("a", 124.0), base("b", 126.0)).template,
        TemplateKind::BlendBassSwap
    );
    // 6 % apart: synced with a ramp that extends beyond the overlap.
    let ramp = pick(base("a", 124.0), base("b", 131.5));
    assert_eq!(ramp.template, TemplateKind::TempoRampBlend);
    match ramp.tempo {
        TempoPlan::Synced {
            ramp_before_beats,
            ramp_after_beats,
            ..
        } => {
            assert!(ramp_before_beats > 0 && ramp_after_beats > 0, "{ramp:?}");
        }
        TempoPlan::Native => panic!("not synced"),
    }
    // Untrusted downbeats on B: never synced.
    let mut shaky = base("b", 125.0);
    shaky.meter_confidence = 0.3;
    assert!(!pick(base("a", 124.0), shaky).template.is_synced());
    // Far apart, B opens beatless: filter fade across B's intro.
    let mut ambient = base("b", 90.0);
    ambient.beatless_intro = true;
    assert_eq!(
        pick(base("a", 124.0), ambient).template,
        TemplateKind::FilterFade
    );
    // Far apart, beats on both sides: echo-out.
    assert_eq!(
        pick(base("a", 124.0), base("b", 90.0)).template,
        TemplateKind::EchoOut
    );
}

#[test]
fn a_track_without_analysis_gets_a_plain_crossfade() {
    let cfg = config();
    let a = Synth::club("a", 124.0, 9, true, 0.5);
    let failed = dj_planner::PlanTrack {
        has_stems: false,
        vocal_lines: None,
        id: id("failed"),
        analysis: None,
        duration_s: 180.0,
    };
    let planner = Planner::new(vec![plan_track(&a), failed], &cfg);
    let plan = planner.plan_set(Some(id("a")), &[]).unwrap();
    assert_eq!(
        plan.steps[0].transition.template,
        TemplateKind::PlainCrossfade
    );
    let compiled = compile(&planner, &plan, &cfg).unwrap();
    // It plays whole.
    let played = compiled.tracks[1].end_s - compiled.tracks[1].start_s;
    assert!((played - 180.0).abs() < 1e-4, "{played}");
}

#[test]
fn blends_between_tracks_with_stems_hand_vocals_over() {
    let cfg = config();
    let with_stems = |s: &Synth| dj_planner::PlanTrack {
        has_stems: true,
        ..plan_track(s)
    };
    let a = Synth::club("a", 124.0, 9, true, 0.5);
    let b = Synth::club("b", 125.0, 9, true, 0.6);
    let planner = Planner::new(vec![with_stems(&a), with_stems(&b)], &cfg);
    let plan = planner.plan_set(Some(id("a")), &[]).unwrap();
    let spec = &plan.steps[0].transition;
    assert!(spec.template.is_synced(), "{spec:?}");
    let compiled = compile(&planner, &plan, &cfg).unwrap();
    let vocals = |i: usize| {
        compiled.timeline.clips[i]
            .lanes
            .stems
            .as_ref()
            .and_then(|s| s.vocals.clone())
            .expect("a vocal lane")
    };
    let (va, vb) = (vocals(0), vocals(1));
    let t = &compiled.transitions[0];
    let sr = f64::from(cfg.engine.sample_rate_hz);
    let (from, to) = ((t.pivot_s * sr) as u64, (t.outgoing_end_s * sr) as u64);
    let mut both = 0;
    for at in (from..=to).step_by(480) {
        let (x, y) = (va.value_at(at).unwrap(), vb.value_at(at).unwrap());
        if x > 0.05 && y > 0.05 {
            both += 1;
        }
    }
    assert_eq!(both, 0, "vocals overlapped");
    assert_eq!(va.value_at(from).unwrap(), 1.0);
    assert_eq!(vb.value_at(to).unwrap(), 1.0);
}

#[test]
fn known_vocal_activity_prices_singing_over_singing() {
    let cfg = config();
    let sung = |s: &Synth, v: f32| {
        let mut a = analysis(s);
        for sec in &mut a.sections {
            sec.vocal_activity = Some(v);
        }
        dj_planner::PlanTrack {
            id: a.track_id,
            duration_s: a.duration_s,
            analysis: Some(std::sync::Arc::new(a)),
            has_stems: false,
            vocal_lines: None,
        }
    };
    let a = Synth::club("a", 124.0, 9, true, 0.5);
    let b = Synth::club("b", 125.0, 9, true, 0.6);
    let cost = |v: f32| {
        let planner = Planner::new(vec![sung(&a, v), sung(&b, v)], &cfg);
        let plan = planner.plan_set(Some(id("a")), &[]).unwrap();
        (plan.steps[0].cost, plan.steps[0].transition.template)
    };
    let (quiet, t_quiet) = cost(0.0);
    let (singing, t_singing) = cost(0.9);
    println!(
        "cost without vocals {quiet:.3} ({t_quiet:?}), with both singing {singing:.3} ({t_singing:?})"
    );
    assert!(singing > quiet, "singing over singing must cost more");
    assert!(singing - quiet <= cfg.planner.selection.vocal_overlap_penalty + 1e-9);
}
