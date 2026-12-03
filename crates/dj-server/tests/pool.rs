//! PF-03: a set starts on the first tracks of a folder and takes in the rest as their analysis
//! finishes. Arrival is an input, logged like a command, so replaying the log gives the same
//! set.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use std::collections::HashMap;

use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_planner::{PlanTrack, Planner};
use dj_server::{CommandKind, LogEntry, Session};
use support::{SR, track};

/// Twenty club tracks within sync range of each other, in neighbouring keys.
fn pool() -> Vec<PlanTrack> {
    (0..20)
        .map(|k| {
            let bpm = 120.0 + f64::from(k % 9);
            let tonic = (k * 7) % 12;
            let energy = 0.3 + 0.03 * k as f32;
            track(&format!("t{k:02}"), bpm, tonic, energy).0
        })
        .collect()
}

/// Steps the session's clock in device callbacks of 512 frames up to `until` (samples), as the
/// control loop does, with no quiet.
fn run(session: &mut Session, now: &mut u64, until: u64) {
    while *now < until {
        session.update(*now, 0);
        *now += 512;
    }
}

fn ids(tracks: &[PlanTrack]) -> Vec<TrackId> {
    tracks.iter().map(|t| t.id).collect()
}

/// Seconds of output as the log writes them, back to the sample the control loop was at.
fn sample(at_s: f64) -> u64 {
    (at_s * f64::from(SR)).round() as u64
}

#[test]
fn a_set_starts_on_eight_takes_in_twelve_and_its_log_replays_to_the_same_set() {
    let cfg = Config::default();
    let all = pool();
    let mut known: Vec<PlanTrack> = all[..8].to_vec();
    let mut session = Session::new(Planner::new(known.clone(), &cfg), &cfg, None).unwrap();
    session.log_pool(ids(&known));
    let mut now = 0u64;
    // Twelve arrive in four batches while the set plays; one leaves the folder.
    let arrivals = [
        (20.0, 8..11),
        (150.0, 11..14),
        (330.0, 14..17),
        (500.0, 17..20),
    ];
    for (at_s, range) in arrivals {
        run(&mut session, &mut now, sample(at_s));
        let batch = all[range].to_vec();
        known.extend(batch.iter().cloned());
        let ack = session.library_changed(known.clone(), ids(&batch), Vec::new(), now);
        assert!(ack.accepted, "{ack:?}");
        session.check().unwrap();
    }
    run(&mut session, &mut now, sample(700.0));
    // A track not played yet leaves the folder.
    let order = session.plan().order();
    let gone = all
        .iter()
        .map(|t| t.id)
        .find(|t| !order.contains(t))
        .expect("a track not yet in the set");
    let ack = session.library_changed(known.clone(), Vec::new(), vec![gone], now);
    assert!(ack.accepted, "{ack:?}");
    assert_eq!(session.pool_len(), 19);
    let left_at = session.plan().order().len();
    run(&mut session, &mut now, sample(60.0 * 60.0));
    session.check().unwrap();
    let order = session.plan().order();
    println!("{} tracks played or planned in an hour", order.len());
    let late: Vec<&TrackId> = order
        .iter()
        .filter(|t| ids(&all[8..]).contains(t))
        .collect();
    assert!(
        late.len() >= 6,
        "only {} late arrivals were played",
        late.len()
    );
    assert!(
        !order[left_at..].contains(&gone),
        "a track that left the folder was chosen"
    );
    assert_eq!(session.status(now).errors, 0);

    // Replay: the log as written to `commands.jsonl`, read back.
    let text: Vec<String> = session
        .log()
        .iter()
        .map(|e| serde_json::to_string(e).unwrap())
        .collect();
    let log: Vec<LogEntry> = text
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let by_id: HashMap<TrackId, PlanTrack> = all.iter().map(|t| (t.id, t.clone())).collect();
    let CommandKind::Library { added: first, .. } = &log[0].command.kind else {
        panic!("the log starts with the pool")
    };
    let mut pool: Vec<PlanTrack> = first.iter().map(|t| by_id[t].clone()).collect();
    let mut replay = Session::new(Planner::new(pool.clone(), &cfg), &cfg, None).unwrap();
    replay.log_pool(first.clone());
    let mut at = 0u64;
    for entry in &log[1..] {
        let CommandKind::Library { added, removed } = &entry.command.kind else {
            continue;
        };
        run(&mut replay, &mut at, sample(entry.at_s));
        assert_eq!(at, sample(entry.at_s));
        pool.extend(added.iter().map(|t| by_id[t].clone()));
        let ack = replay.library_changed(pool.clone(), added.clone(), removed.clone(), at);
        assert_eq!(ack, entry.ack);
    }
    run(&mut replay, &mut at, now);
    assert_eq!(replay.plan().order(), session.plan().order());
    assert_eq!(
        replay.compiled().timeline.clips,
        session.compiled().timeline.clips
    );
}

#[test]
fn a_pool_that_leaves_out_a_track_the_set_needs_is_refused() {
    let cfg = Config::default();
    let all = pool();
    let mut session = Session::new(Planner::new(all[..8].to_vec(), &cfg), &cfg, None).unwrap();
    let mut now = 0;
    run(&mut session, &mut now, sample(10.0));
    let playing = session.plan().first;
    let without: Vec<PlanTrack> = all[..8]
        .iter()
        .filter(|t| t.id != playing)
        .cloned()
        .collect();
    let ack = session.library_changed(without, Vec::new(), vec![playing], now);
    assert!(!ack.accepted, "{ack:?}");
    session.check().unwrap();
    // A client cannot change the pool.
    let ack = session.command(
        dj_server::Command {
            caller: "test".into(),
            request_id: "r".into(),
            idempotency_key: None,
            kind: CommandKind::Library {
                added: Vec::new(),
                removed: vec![playing],
            },
        },
        now,
    );
    assert!(!ack.accepted);
    assert_eq!(session.pool_len(), 8);
}

/// GW-06: a client retrying a command across a restart (with the same idempotency key) gets
/// the first acknowledgement, and the command is not applied twice: the keys are rebuilt from
/// the command log.
#[test]
fn idempotency_keys_survive_a_restart_through_the_command_log() {
    let cfg = Config::default();
    let all = pool();
    let mut first = Session::new(Planner::new(all[..8].to_vec(), &cfg), &cfg, None).unwrap();
    let mut now = 0;
    run(&mut first, &mut now, sample(30.0));
    let order = first.plan().order();
    let wanted = all[..8]
        .iter()
        .map(|t| t.id)
        .find(|t| !order.contains(t))
        .unwrap();
    let command = dj_server::Command {
        caller: "test".into(),
        request_id: "r1".into(),
        idempotency_key: Some("k-play-next".into()),
        kind: CommandKind::PlayNext(wanted),
    };
    let ack = first.command(command.clone(), now);
    assert!(ack.accepted, "{ack:?}");
    let log: Vec<LogEntry> = first
        .log()
        .iter()
        .map(|e| serde_json::from_str(&serde_json::to_string(e).unwrap()).unwrap())
        .collect();

    // The process restarts: a new session, the log read back.
    let mut second = Session::new(Planner::new(all[..8].to_vec(), &cfg), &cfg, None).unwrap();
    second.remember(&log);
    let before = second.plan().clone();
    let retry = dj_server::Command {
        request_id: "r1-retry".into(),
        ..command
    };
    let again = second.command(retry, 0);
    assert_eq!(again.message, ack.message);
    assert_eq!(again.request_id, "r1-retry");
    assert_eq!(second.plan(), &before, "the retry was not applied");
    assert!(second.log().is_empty(), "a repeat is not logged again");
}
