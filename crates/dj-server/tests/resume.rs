//! Crash recovery: a snapshot taken mid-set resumes in a new engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_server::{CommandKind, Session, Snapshot};
use support::*;

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn a_snapshot_resumes_with_a_fade_in_at_the_saved_position() {
    let mut rig = Rig::new();
    rig.run(190.0);
    // Pending requests that must survive the restart.
    let order = rig.session.plan().order();
    let unplayed: Vec<_> = ["b", "c", "d", "e", "f", "g", "h"]
        .iter()
        .map(|n| id(n))
        .filter(|t| !order.contains(t))
        .collect();
    let next = unplayed[0];
    let soon = unplayed[1];
    assert!(rig.command(CommandKind::PlayNext(next)).accepted);
    assert!(
        rig.command(CommandKind::PlaySoon {
            track: soon,
            within: Some(3)
        })
        .accepted
    );
    rig.run(1.0);
    let snapshot = rig.session.snapshot(rig.now());
    let json = serde_json::to_string(&snapshot).unwrap();
    let restored: Snapshot = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, snapshot);
    println!(
        "snapshot at {:.1} s: playing {:?} at {:.2} s; {} played before; queue {}; {} deadlines",
        snapshot.at_s,
        snapshot.current,
        snapshot.position_s,
        snapshot.history.len(),
        snapshot.queue.len(),
        snapshot.deadlines.len()
    );

    // A new process.
    let mut fresh = Rig::with(|planner, cfg| Session::resume(planner, cfg, &restored).unwrap());
    let plan = fresh.session.plan().clone();
    assert_eq!(plan.first, snapshot.current);
    assert!((plan.first_start_s - snapshot.position_s).abs() < 0.01);
    fresh.run(6.0);
    let order = fresh.session.plan().order();
    assert_eq!(order[1], next, "the play_next request survived");
    let soon_at = order.iter().position(|t| *t == soon).unwrap();
    assert!(soon_at <= 3, "play_soon deadline survived: at {soon_at}");
    for t in &snapshot.history {
        assert!(
            !order.contains(t),
            "replayed a track from before the restart"
        );
    }
    assert!(
        !snapshot.history.is_empty(),
        "a transition should have completed"
    );
    fresh.session.check().unwrap();
    // Fades in: the first quarter second is much quieter than seconds 3 to 4.
    let sr = SR as usize;
    let start = rms(&fresh.played[..sr / 4]);
    let later = rms(&fresh.played[3 * sr..4 * sr]);
    let step = fresh
        .played
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    println!("resume: rms first 0.25 s {start:.4}, at 3-4 s {later:.4}, largest step {step:.4}");
    assert!(start < later * 0.3, "no fade-in");
    assert!(step < 0.05);
    assert_eq!(fresh.ctl.status().xruns, 0);
}
