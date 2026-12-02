//! Transition records (ADR 0027): every transition gets an id and a record that says what was
//! played, why, and by which build; a resumed set continues the numbering.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_planner::Planner;
use dj_server::record::{RecordTrack, recipe, transition_id};
use dj_server::{Cause, Command, CommandKind, RecordContext, Session, TransitionRecord};
use support::*;

fn planner(cfg: &Config) -> Planner {
    Planner::new(library().into_iter().map(|(t, _)| t).collect(), cfg)
}

fn describe(id: TrackId) -> RecordTrack {
    RecordTrack {
        id: id.to_string(),
        ..RecordTrack::default()
    }
}

/// Drives `session` (no engine: the session only needs output time) for `seconds`, recording
/// every transition that starts, and returns the records.
fn drive(
    session: &mut Session,
    from_s: f64,
    seconds: f64,
    session_id: &str,
    recorded: &mut usize,
) -> Vec<TransitionRecord> {
    let mut out = Vec::new();
    let ctx = RecordContext {
        session_id,
        commit: "test",
        track: &describe,
        at_unix_ms: 0,
    };
    let steps = (seconds / 0.1) as u64;
    for k in 0..steps {
        let now = ((from_s + k as f64 * 0.1) * f64::from(SR)) as u64;
        session.update(now, 0);
        while *recorded < session.transitions_started(now) {
            out.extend(session.record(*recorded, &ctx));
            *recorded += 1;
        }
    }
    out
}

#[test]
fn three_transitions_give_three_records_whose_ids_match() {
    let cfg = Config::default();
    let mut session = Session::new(planner(&cfg), &cfg, Some(id("a"))).unwrap();
    let mut recorded = 0;
    let mut records = Vec::new();
    let mut at = 0.0;
    while records.len() < 3 && at < 3_000.0 {
        records.extend(drive(&mut session, at, 30.0, "s1", &mut recorded));
        at += 30.0;
        // Skip now and then, so the set moves along and causes vary.
        if records.len() == 1 {
            let now = (at * f64::from(SR)) as u64;
            let ack = session.command(
                Command {
                    caller: "t".into(),
                    request_id: "r".into(),
                    idempotency_key: None,
                    kind: CommandKind::Skip,
                },
                now,
            );
            println!("skip: {}", ack.message);
        }
    }
    assert!(records.len() >= 3, "only {} transitions", records.len());
    for (k, r) in records.iter().enumerate() {
        assert_eq!(r.kind, "transition");
        assert_eq!(r.id, transition_id("s1", k as u64 + 1));
        assert_eq!(r.recipe, recipe(&r.spec));
        assert_eq!(r.from.id, r.spec.outgoing.to_string());
        assert_eq!(r.to.id, r.spec.incoming.to_string());
        assert_eq!(r.situation.position, k + 1);
        assert_eq!(r.situation.played.len(), k);
        assert_eq!(r.build.planner_version, dj_planner::PLANNER_VERSION);
        assert!(!r.build.planner_config.is_empty());
        assert!(r.build.analyzer_version.is_some());
        assert_eq!(r.timeline.clips.len(), 2, "the two clips of the transition");
        assert!(r.start_s <= r.pivot_s && r.pivot_s <= r.end_s + 1e-9);
        assert!((0.0..=1.0).contains(&r.exit_share));
        // Round-trips as one JSON line.
        let line = serde_json::to_string(r).unwrap();
        assert!(!line.contains('\n'));
        let back: TransitionRecord = serde_json::from_str(&line).unwrap();
        assert_eq!(&back, r);
        println!(
            "{} {:?} {:?} cost {:.2} exit {:?} entry {:?}",
            r.id,
            r.spec.template,
            r.cause,
            r.cost,
            r.exit_point.as_ref().map(|p| p.bar),
            r.entry_point.as_ref().map(|p| p.bar)
        );
    }
    assert!(records.iter().any(|r| r.cause == Cause::Skip));
    assert!(records.iter().any(|r| r.cause == Cause::Planned));
    // The DJ's own choices carry their shortlist and the cost by part.
    for r in &records {
        assert!((r.cost_parts.total() - r.cost).abs() < 1e-9, "{r:?}");
        if r.cause == Cause::Planned {
            assert!(!r.shortlist.is_empty());
            assert_eq!(r.shortlist.iter().filter(|c| c.chosen).count(), 1);
            assert!(r.chosen_rank.is_some());
        } else {
            assert!(r.shortlist.is_empty());
        }
    }
}

#[test]
fn a_resumed_set_continues_the_numbering() {
    let cfg = Config::default();
    let mut session = Session::new(planner(&cfg), &cfg, Some(id("a"))).unwrap();
    let mut recorded = 0;
    let mut records = Vec::new();
    let mut at = 0.0;
    while records.len() < 2 && at < 3_000.0 {
        records.extend(drive(&mut session, at, 30.0, "s1", &mut recorded));
        at += 30.0;
    }
    let now = (at * f64::from(SR)) as u64;
    let snapshot = session.snapshot(now);
    let played_before = snapshot.history.len() as u64;
    let mut resumed = Session::resume(planner(&cfg), &cfg, &snapshot).unwrap();
    assert_eq!(resumed.transition_number(0), played_before + 1);
    let mut recorded = 0;
    let mut more = Vec::new();
    let mut at = 0.0;
    while more.is_empty() && at < 3_000.0 {
        more.extend(drive(&mut resumed, at, 30.0, "s2", &mut recorded));
        at += 30.0;
    }
    assert_eq!(more[0].id, transition_id("s2", played_before + 1));
    assert_eq!(more[0].situation.played.len() as u64, played_before);
}

#[test]
fn a_request_is_recorded_as_a_request() {
    let cfg = Config::default();
    let mut session = Session::new(planner(&cfg), &cfg, Some(id("a"))).unwrap();
    let order = session.plan().order();
    let wanted = ["b", "c", "d", "e", "f", "g", "h"]
        .iter()
        .map(|n| id(n))
        .find(|t| !order[..2].contains(t))
        .unwrap();
    let ack = session.command(
        Command {
            caller: "t".into(),
            request_id: "r".into(),
            idempotency_key: None,
            kind: CommandKind::PlayNext(wanted),
        },
        0,
    );
    assert!(ack.accepted, "{}", ack.message);
    let mut recorded = 0;
    let mut records = Vec::new();
    let mut at = 0.0;
    while records.is_empty() && at < 3_000.0 {
        records.extend(drive(&mut session, at, 30.0, "s1", &mut recorded));
        at += 30.0;
    }
    assert_eq!(records[0].to.id, wanted.to_string());
    assert_eq!(records[0].cause, Cause::Request);
}

#[test]
fn commands_give_signals() {
    use dj_server::{SignalKind, signal_for_command};
    let cfg = Config::default();
    let mut session = Session::new(planner(&cfg), &cfg, Some(id("a"))).unwrap();
    let mut recorded = 0;
    // Into the set, then requests and two skips.
    drive(&mut session, 0.0, 40.0, "s", &mut recorded);
    let now = (40.0 * f64::from(SR)) as u64;
    let order = session.plan().order();
    let free: Vec<TrackId> = ["b", "c", "d", "e", "f", "g", "h"]
        .iter()
        .map(|n| id(n))
        .filter(|t| !order.contains(t))
        .collect();
    let mut send = |kind: CommandKind| {
        session.command(
            Command {
                caller: "t".into(),
                request_id: "r".into(),
                idempotency_key: None,
                kind,
            },
            now,
        );
        let entry = session.log().last().unwrap().clone();
        signal_for_command(&session, "s", now, SR, &entry, 0)
    };
    let soon = send(CommandKind::PlaySoon {
        track: free[0],
        within: Some(3),
    })
    .unwrap();
    assert_eq!(soon.signal, SignalKind::PlaySoon);
    assert_eq!(soon.target, Some(free[0].to_string()));
    assert!(send(CommandKind::Status).is_none());
    let skip = send(CommandKind::Skip).unwrap();
    assert_eq!(skip.signal, SignalKind::Skip);
    assert!(skip.causes.is_some(), "{skip:?}");
    assert_eq!(skip.track, id("a").to_string());
    assert!(skip.track_share.is_some_and(|s| s > 0.0 && s < 1.0));
    let sooner = send(CommandKind::Skip).unwrap();
    assert_eq!(sooner.signal, SignalKind::Sooner);
    assert_eq!(sooner.causes, skip.causes);
    assert!(sooner.last_transition.is_none());
    let line = serde_json::to_string(&sooner).unwrap();
    assert!(line.contains("\"signal\":\"sooner\""), "{line}");
}
