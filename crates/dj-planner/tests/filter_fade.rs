//! A filter fade into a song that is beatless for most of its length (TX-13): the fade starts
//! B on a phrase start inside its entry window, so B keeps time of its own after the fade.
//! Before, the fade took the latest phrase start of B's beatless stretch, near B's end: on the
//! real set such songs played 17 to 36 s from 70 % of their length.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dj_core::transition::TemplateKind;
use dj_planner::{PlanTrack, Planner, SetState};
use support::*;

/// b: 56 beatless bars, then 16 bars with a beat and 8 of outro (70 % without a beat).
fn mostly_beatless() -> Synth {
    let mut b = Synth::club("b", 124.0, 9, true, 0.4);
    b.beatless_intro = true;
    b.intro_bars = 56;
    b.body_bars = 16;
    b.outro_bars = 8;
    b
}

fn planner(tracks: Vec<PlanTrack>) -> Planner {
    Planner::new(tracks, &config())
}

fn state() -> SetState {
    SetState {
        history: vec![id("a")],
        current_pitch: 0,
        current_free_from_s: 0.0,
        set_length: 2,
        recent: Vec::new(),
        seed: 0,
    }
}

fn mapped(s: &Synth) -> PlanTrack {
    let mut a = analysis(s);
    with_mix_map(&mut a);
    let (id, duration_s) = (a.track_id, a.duration_s);
    PlanTrack::new(id, Some(std::sync::Arc::new(a)), duration_s)
}

#[test]
fn a_filter_fade_enters_a_mostly_beatless_song_inside_its_entry_window() {
    let a = Synth::club("a", 124.0, 9, true, 0.5);
    let b = mostly_beatless();
    let cfg = config();
    let until_fraction = cfg.planner.selection.entry_until_fraction;
    // With and without a mix map (the map's entries, and the cues' when there is none).
    for (name, tracks) in [
        ("cues", vec![plan_track(&a), plan_track(&b)]),
        ("mix map", vec![mapped(&a), mapped(&b)]),
    ] {
        let p = planner(tracks);
        let analysis = analysis(&b);
        let (start, end) = (analysis.bounds.start_s, analysis.bounds.end_s);
        let latest = start + until_fraction * (end - start);
        let fades: Vec<_> = p
            .techniques(&state(), id("b"))
            .unwrap()
            .into_iter()
            .filter(|s| s.transition.template == TemplateKind::FilterFade)
            .collect();
        assert!(!fades.is_empty(), "{name}: no filter fade offered");
        for step in fades {
            let t = &step.transition;
            assert!(
                t.incoming_s <= latest + 1e-6,
                "{name}: B enters at {:.1} s, past its entry window ({latest:.1} s of {end:.1} s)",
                t.incoming_s
            );
            // B has most of its length left once the fade is over.
            assert!(
                end - (t.incoming_s + t.length_s) >= 0.5 * (end - start),
                "{name}: {:.1} s of B left after the fade",
                end - (t.incoming_s + t.length_s)
            );
        }
    }
}
