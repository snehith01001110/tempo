//! Clips a transition adds (EN-02, ADR 0025): a tease of the incoming song before its real
//! entry, an acapella; the set's clips against its order.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dj_core::stems::Stem;
use dj_core::timeline::{Clip, WarpAnchor, WarpMap};
use dj_core::transition::ClipRole;
use dj_planner::{Compiled, PlanError, Planner, SetPlan, SetState, compile};
use support::*;

fn planner() -> Planner {
    let tracks = [
        Synth::club("a", 124.0, 9, true, 0.3),
        Synth::club("b", 124.0, 9, true, 0.55),
    ];
    Planner::new(tracks.iter().map(plan_track).collect(), &config())
}

/// a, then b by the planner's cheapest technique.
fn compiled(planner: &Planner) -> Compiled {
    let state = SetState {
        history: vec![id("a")],
        current_pitch: 0,
        current_free_from_s: 0.0,
        set_length: 2,
        recent: Vec::new(),
        seed: 0,
    };
    let step = planner
        .techniques(&state, id("b"))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let plan = SetPlan {
        first: id("a"),
        first_start_s: 0.0,
        fade_in_s: 0.0,
        steps: vec![step],
    };
    compile(planner, &plan, &config()).unwrap()
}

/// `seconds` of `track` from source second `from_s`, at output second `at_s`, natively.
fn clip_of(base: &Clip, track: &str, deck: u8, at_s: f64, from_s: f64, seconds: f64) -> Clip {
    let sr = 48_000.0;
    let anchor = |out_s: f64, src_s: f64| WarpAnchor {
        output_sample: (out_s * sr) as u64,
        source_frame: src_s * sr,
        jump_to: None,
    };
    Clip {
        deck,
        media: dj_core::timeline::MediaRef {
            track_id: id(track),
            path: None,
        },
        warp: WarpMap {
            anchors: vec![
                anchor(at_s, from_s),
                anchor(at_s + seconds, from_s + seconds),
            ],
        },
        lanes: Default::default(),
        sources: None,
        ..base.clone()
    }
}

#[test]
fn a_tease_of_the_incoming_song_ends_before_its_real_entry() {
    let p = planner();
    let mut c = compiled(&p);
    let order = [id("a"), id("b")];
    c.check_clips(&order).unwrap();
    assert_eq!(
        c.transitions[0].clips,
        vec![(0, ClipRole::Outgoing), (1, ClipRole::Incoming)]
    );
    let entry_s = c.timeline.clips[1].warp.span().unwrap().0 as f64 / 48_000.0;
    assert!(entry_s > 40.0, "b enters at {entry_s} s");
    // Eight seconds of b's body, without its vocal, on deck 2, 20 s before b's real entry.
    let mut tease = clip_of(&c.timeline.clips[1], "b", 2, entry_s - 28.0, 60.0, 8.0);
    tease.sources = Some(vec![Stem::Drums, Stem::Bass, Stem::Other]);
    let k = c.add_clip(0, tease.clone(), ClipRole::Tease, 4).unwrap();
    assert_eq!(k, 2);
    c.check_clips(&order).unwrap();
    let roles: Vec<ClipRole> = c.transition_clips(0).iter().map(|(_, r)| *r).collect();
    assert_eq!(
        roles,
        [ClipRole::Outgoing, ClipRole::Incoming, ClipRole::Tease]
    );
    // A tease that runs into the real entry, or is of the other song: refused, nothing added.
    let late = clip_of(&c.timeline.clips[1], "b", 3, entry_s - 4.0, 60.0, 8.0);
    assert!(matches!(
        c.add_clip(0, late, ClipRole::Tease, 4),
        Err(PlanError::BadClip(_))
    ));
    let wrong = clip_of(&c.timeline.clips[1], "a", 3, entry_s - 28.0, 60.0, 8.0);
    assert!(matches!(
        c.add_clip(0, wrong, ClipRole::Tease, 4),
        Err(PlanError::BadClip(_))
    ));
    // On a deck a clip already holds: the timeline refuses it.
    let busy = clip_of(&c.timeline.clips[1], "b", 2, entry_s - 26.0, 60.0, 4.0);
    assert!(matches!(
        c.add_clip(0, busy, ClipRole::Tease, 4),
        Err(PlanError::Timeline(_))
    ));
    assert_eq!(c.timeline.clips.len(), 3);
    // A clip nobody declared repeats a track: the set's check finds it.
    let mut stray = c.clone();
    stray
        .timeline
        .clips
        .push(clip_of(&c.timeline.clips[1], "b", 3, 1.0, 100.0, 4.0));
    assert!(
        stray
            .check_clips(&order)
            .unwrap_err()
            .contains("repeats a track")
    );
    // Declared as a tease but moved past the entry after the fact: found too.
    let mut moved = c.clone();
    for a in &mut moved.timeline.clips[2].warp.anchors {
        a.output_sample += (30.0 * 48_000.0) as u64;
    }
    assert!(
        moved
            .check_clips(&order)
            .unwrap_err()
            .contains("real entry")
    );
}

#[test]
fn an_acapella_of_either_song_on_a_deck_of_its_own() {
    let p = planner();
    let mut c = compiled(&p);
    let order = [id("a"), id("b")];
    let start = c.timeline.clips[1].warp.span().unwrap().0 as f64 / 48_000.0;
    // a's vocal over a's own passage while a plays whole: the same stems over the same part
    // of a, refused by the timeline.
    let (lo, hi) = c.timeline.clips[0].source_range().unwrap();
    let (lo, hi) = (lo / 48_000.0, hi / 48_000.0);
    let mut vocal = clip_of(&c.timeline.clips[0], "a", 2, start, (lo + hi) / 2.0, 4.0);
    vocal.sources = Some(vec![Stem::Vocals]);
    assert!(matches!(
        c.add_clip(0, vocal.clone(), ClipRole::Acapella, 4),
        Err(PlanError::Timeline(_))
    ));
    // Once a is out, its last vocal phrase alone over b: allowed.
    let a_out = c.timeline.clips[0].warp.span().unwrap().1 as f64 / 48_000.0;
    let mut vocal = clip_of(&c.timeline.clips[0], "a", 2, a_out + 0.5, hi - 4.0, 4.0);
    vocal.sources = Some(vec![Stem::Vocals]);
    c.add_clip(0, vocal, ClipRole::Acapella, 4).unwrap();
    c.check_clips(&order).unwrap();
    // A song neither leaving nor arriving: refused.
    let mut other = clip_of(&c.timeline.clips[0], "c", 3, start, 10.0, 4.0);
    other.sources = Some(vec![Stem::Vocals]);
    assert!(c.add_clip(0, other, ClipRole::Acapella, 4).is_err());
    // An outgoing or incoming clip is compiled, never added.
    let again = clip_of(&c.timeline.clips[0], "a", 3, 1.0, 1.0, 2.0);
    assert!(c.add_clip(0, again, ClipRole::Incoming, 4).is_err());
}
