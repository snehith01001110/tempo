//! What the session reports to operators: the track position and pending requests (M7, UI-03).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use std::collections::BTreeSet;

use dj_core::ids::TrackId;
use dj_server::{CommandKind, Snapshot};
use support::*;

#[test]
fn position_advances_and_is_unknown_only_before_a_tracks_audio() {
    let mut rig = Rig::new();
    rig.capture = false;
    let sr = f64::from(SR);
    let mut last: Option<(TrackId, f64)> = None;
    let mut tracks = BTreeSet::new();
    let (mut known, mut unknown) = (0u32, 0u32);
    for _ in 0..4000 {
        rig.run(0.1);
        let now = rig.now();
        let st = rig.session.status(now);
        tracks.insert(st.current);
        match st.position_s {
            Some(p) => {
                known += 1;
                if let Some((t, q)) = last
                    && t == st.current
                {
                    assert!(p >= q - 1e-6, "position ran backwards: {q} then {p}");
                }
                last = Some((st.current, p));
            }
            None => {
                unknown += 1;
                // Only allowed while the current track's audio has not started yet.
                let clip = rig
                    .session
                    .compiled()
                    .timeline
                    .clips
                    .iter()
                    .find(|c| c.media.track_id == st.current)
                    .expect("the current track has a clip");
                let (start, _) = clip.warp.span().unwrap();
                assert!(
                    start > now,
                    "position unknown at {:.2} s although the audio started at {:.2} s",
                    now as f64 / sr,
                    start as f64 / sr
                );
            }
        }
    }
    println!(
        "{} tracks; position known {known} times, unknown {unknown} times",
        tracks.len()
    );
    assert!(tracks.len() >= 2, "the set moved on to another track");
    assert!(known > 9 * unknown, "position mostly known");
}

#[test]
fn requests_are_listed_until_committed_and_bridges_are_not() {
    let mut rig = Rig::new();
    rig.capture = false;
    rig.run(20.0);
    let order = rig.session.plan().order();
    let unplayed: Vec<TrackId> = ["b", "c", "d", "e", "f", "g", "h", "i", "j"]
        .iter()
        .map(|n| id(n))
        .filter(|t| !order.contains(t))
        .collect();
    // A far tempo, so that a route through bridge tracks is worth it when there is room.
    let soon = id("j");
    let next = *unplayed.iter().find(|t| **t != soon).unwrap();

    assert!(
        rig.command(CommandKind::PlaySoon {
            track: soon,
            within: Some(3)
        })
        .accepted
    );
    let st = rig.session.status(rig.now());
    assert_eq!(st.requests.len(), 1, "{:?}", st.requests);
    assert_eq!(st.requests[0].0, soon);
    assert!(st.requests[0].1.is_some_and(|w| (1..=3).contains(&w)));

    assert!(rig.command(CommandKind::PlayNext(next)).accepted);
    let st = rig.session.status(rig.now());
    let listed: Vec<TrackId> = st.requests.iter().map(|r| r.0).collect();
    assert!(
        listed.contains(&next) && listed.contains(&soon),
        "{listed:?}"
    );
    assert_eq!(st.requests.iter().find(|r| r.0 == next).unwrap().1, None);

    // The queue may hold bridge tracks; they are never listed.
    let queue = rig.session.snapshot(rig.now()).queue;
    println!("queue {} tracks, listed {}", queue.len(), listed.len());
    for t in &listed {
        assert!(*t == next || *t == soon, "an unrequested track is listed");
    }

    // Each request leaves the list once its transition is committed.
    let mut left_next = false;
    for _ in 0..1200 {
        rig.run(1.0);
        let st = rig.session.status(rig.now());
        let listed: Vec<TrackId> = st.requests.iter().map(|r| r.0).collect();
        let played = rig.session.plan().order();
        for t in [next, soon] {
            if listed.contains(&t) {
                continue;
            }
            assert!(
                played.contains(&t),
                "a request vanished before it was committed"
            );
        }
        left_next |= !listed.contains(&next);
        if listed.is_empty() {
            break;
        }
        for t in &listed {
            assert!(*t == next || *t == soon, "an unrequested track is listed");
        }
    }
    assert!(left_next, "play_next was committed");
    assert!(
        rig.session.status(rig.now()).requests.is_empty(),
        "both requests were committed"
    );
}

#[test]
fn requests_survive_a_snapshot_and_old_snapshots_still_load() {
    let mut rig = Rig::new();
    rig.capture = false;
    rig.run(20.0);
    let order = rig.session.plan().order();
    let next = ["b", "c", "d", "e", "f", "g", "h"]
        .iter()
        .map(|n| id(n))
        .find(|t| !order.contains(t))
        .unwrap();
    assert!(rig.command(CommandKind::PlayNext(next)).accepted);
    let snapshot = rig.session.snapshot(rig.now());
    assert_eq!(snapshot.requested, vec![next]);

    let fresh =
        Rig::with(|planner, cfg| dj_server::Session::resume(planner, cfg, &snapshot).unwrap());
    let st = fresh.session.status(fresh.now());
    assert_eq!(st.requests, vec![(next, None)]);

    // A snapshot written before `requested` existed.
    let mut old = serde_json::to_value(&snapshot).unwrap();
    old.as_object_mut().unwrap().remove("requested");
    let parsed: Snapshot = serde_json::from_value(old).unwrap();
    assert!(parsed.requested.is_empty());
}

#[test]
fn an_unavailable_track_is_never_planned_again() {
    let mut rig = Rig::new();
    rig.capture = false;
    rig.run(10.0);
    let order = rig.session.plan().order();
    let next = order[1];
    let errors = rig.session.status(rig.now()).errors;
    assert!(rig.session.mark_unavailable(next, rig.now()));
    rig.sync();
    assert!(
        !rig.session.plan().order().contains(&next),
        "replanned without it"
    );
    assert_eq!(rig.session.status(rig.now()).errors, errors + 1);
    // Every counted error says what it was (GW-05: the soak printed only a count).
    assert!(
        rig.session
            .error_causes()
            .iter()
            .any(|(c, n)| c == "a track became unavailable" && *n == 1),
        "{:?}",
        rig.session.error_causes()
    );
    let ack = rig.command(CommandKind::PlayNext(next));
    assert!(!ack.accepted, "{ack:?}");
    rig.run(120.0);
    assert!(!rig.session.plan().order().contains(&next));
    rig.session.check().unwrap();
}
