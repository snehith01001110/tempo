//! TX-04: an audition's result arrives as a command. It changes the next transition only while
//! that transition is still the next one and not committed; what it chose plays; and replaying
//! the command log gives the same set whatever the timing was.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_core::config::Config;
use dj_planner::audition::Mode;
use dj_planner::{AuditionNote, AuditionResult, PlanTrack, Planner};
use dj_server::{Command, CommandKind, LogEntry, Session};
use support::{SR, track};

fn pool() -> Vec<PlanTrack> {
    (0..12)
        .map(|k| {
            let bpm = 120.0 + f64::from(k % 7);
            let tonic = (k * 7) % 12;
            track(&format!("a{k:02}"), bpm, tonic, 0.3 + 0.04 * k as f32).0
        })
        .collect()
}

fn run(session: &mut Session, now: &mut u64, until: u64) {
    while *now < until {
        session.update(*now, 0);
        *now += 512;
    }
}

fn sample(at_s: f64) -> u64 {
    (at_s * f64::from(SR)).round() as u64
}

fn command(kind: CommandKind, n: u32) -> Command {
    Command {
        caller: "audition".into(),
        request_id: format!("audition-{n}"),
        idempotency_key: None,
        kind,
    }
}

/// Settles each next transition with the planner's second candidate (as an audition that
/// rejected the first would), and returns how many were changed. A transition is handed out
/// once: `seen` keeps those that were.
fn settle(
    session: &mut Session,
    now: u64,
    n: &mut u32,
    seen: &mut Vec<dj_core::transition::TransitionSpec>,
) -> usize {
    let Some((_, _, state, chosen, _)) = session.audition_job(now) else {
        return 0;
    };
    assert!(
        !seen.contains(&chosen.transition),
        "a settled transition was handed out again"
    );
    seen.push(chosen.transition.clone());
    let candidates = session
        .planner()
        .audition_candidates(&state, &chosen, 4)
        .unwrap();
    let plays = candidates.get(1).unwrap_or(&chosen).clone();
    *n += 1;
    let ack = session.command(
        command(
            CommandKind::Auditioned(Box::new(AuditionResult {
                predicted: chosen.transition.clone(),
                plays: plays.transition.clone(),
                note: AuditionNote {
                    mode: Mode::Auditioned,
                    renders: 2,
                    repairs: Vec::new(),
                    chosen: Some(1),
                    ..AuditionNote::default()
                },
            })),
            *n,
        ),
        now,
    );
    session.check().unwrap();
    if !ack.accepted {
        // An earlier exit chosen too close to the commit point plays as predicted.
        assert!(ack.message.contains("commit point"), "{ack:?}");
        return 0;
    }
    let i = session
        .plan()
        .steps
        .iter()
        .position(|s| s.transition == plays.transition)
        .expect("what the audition chose is planned");
    assert!(session.audition_note(i).is_some());
    // The inspector reads the note from the transition's detail (SH-10), with its clips'
    // roles: outgoing, then incoming.
    let detail = session.transition_detail(i, "set", false).unwrap();
    assert_eq!(detail.audition.as_ref(), session.audition_note(i));
    assert_eq!(
        detail.decks.iter().map(|d| d.role).collect::<Vec<_>>(),
        dj_core::transition::ClipRole::TWO_CLIPS
    );
    assert!(detail.decks.iter().all(|d| d.sources.is_none()));
    usize::from(plays.transition != chosen.transition)
}

#[test]
fn an_audition_settles_the_next_transition_and_the_log_replays_it() {
    let cfg = Config::default();
    let all = pool();
    let mut session = Session::new(Planner::new(all.clone(), &cfg), &cfg, None).unwrap();
    let mut now = 0u64;
    let (mut n, mut changed, mut seen) = (0u32, 0usize, Vec::new());
    while now < sample(30.0 * 60.0) {
        changed += settle(&mut session, now, &mut n, &mut seen);
        let until = now + sample(0.5);
        run(&mut session, &mut now, until);
    }
    session.check().unwrap();
    assert_eq!(session.status(now).errors, 0);
    assert!(
        changed >= 3,
        "only {changed} auditions changed a transition"
    );

    // A result for a transition that is not the next one any more is refused.
    let stale = session
        .log()
        .iter()
        .find_map(|e| match &e.command.kind {
            CommandKind::Auditioned(r) => Some(r.clone()),
            _ => None,
        })
        .unwrap();
    let ack = session.command(command(CommandKind::Auditioned(stale), 999), now);
    assert!(!ack.accepted, "{ack:?}");

    // Replay: the log read back, each audition applied at the time it was logged.
    let log: Vec<LogEntry> = session
        .log()
        .iter()
        .map(|e| serde_json::from_str(&serde_json::to_string(e).unwrap()).unwrap())
        .collect();
    let mut replay = Session::new(Planner::new(all, &cfg), &cfg, None).unwrap();
    let mut at = 0u64;
    for entry in &log {
        run(&mut replay, &mut at, sample(entry.at_s));
        let ack = replay.command(entry.command.clone(), at);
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
fn a_skips_audition_chooses_inside_the_skips_window() {
    // TX-12: a skip auditions its short list, and every candidate on it leaves within the
    // wait the skip promised; what the audition chose plays, and the skip stays pending.
    let cfg = Config::default();
    let mut session = Session::new(Planner::new(pool(), &cfg), &cfg, None).unwrap();
    let mut now = 0u64;
    run(&mut session, &mut now, sample(40.0));
    let ack = session.command(command(CommandKind::Skip, 1), now);
    assert!(ack.accepted, "{ack:?}");
    let (_, _, state, chosen, window) = session.audition_job(now).unwrap();
    let window = window.expect("the next transition is the skip's");
    let inside = |s: &dj_planner::Step| {
        s.transition.outgoing_s >= window.0 - 1e-3 && s.transition.outgoing_s <= window.1 + 1e-3
    };
    assert!(inside(&chosen));
    let candidates = session
        .planner()
        .skip_audition_candidates(&state, &chosen, 4, window)
        .unwrap();
    let unwindowed = session
        .planner()
        .audition_candidates(&state, &chosen, 4)
        .unwrap();
    println!(
        "window {:.1} to {:.1} s; skip candidates {:?}; without the window {} of {} outside it",
        window.0,
        window.1,
        candidates
            .iter()
            .map(|c| (c.transition.variant(), c.transition.outgoing_s))
            .collect::<Vec<_>>(),
        unwindowed.iter().filter(|c| !inside(c)).count(),
        unwindowed.len()
    );
    assert!(candidates.len() >= 2, "a skip has a short list");
    assert!(candidates.iter().all(inside));
    let plays = candidates[1].clone();
    let ack = session.command(
        command(
            CommandKind::Auditioned(Box::new(AuditionResult {
                predicted: chosen.transition.clone(),
                plays: plays.transition.clone(),
                note: AuditionNote {
                    mode: Mode::Auditioned,
                    renders: 2,
                    chosen: Some(1),
                    ..AuditionNote::default()
                },
            })),
            2,
        ),
        now,
    );
    assert!(ack.accepted, "{ack:?}");
    session.check().unwrap();
    let i = session
        .pending_skip_index()
        .expect("the skip is still pending");
    assert_eq!(session.plan().steps[i].transition, plays.transition);
    assert!(session.status(now).pending_skip.is_some());
}
