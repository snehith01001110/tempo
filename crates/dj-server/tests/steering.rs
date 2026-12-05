//! Steering the DJ's choices (HU-06): take a song from the shortlist, veto one, ask for a
//! technique. The DJ keeps the timing; each is acknowledged in words, survives replans and a
//! restart, and is recorded as a nudge.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::transition::TemplateKind;
use dj_planner::Planner;
use dj_server::{Ack, Cause, Command, CommandKind, Session, Snapshot};
use support::*;

fn planner(cfg: &Config) -> Planner {
    Planner::new(library().into_iter().map(|(t, _)| t).collect(), cfg)
}

fn send(session: &mut Session, kind: CommandKind, now: u64) -> Ack {
    let ack = session.command(
        Command {
            caller: "t".into(),
            request_id: "r".into(),
            idempotency_key: None,
            kind,
        },
        now,
    );
    println!("{}: {}", ack.accepted, ack.message);
    ack
}

fn fresh() -> (Session, u64) {
    let cfg = Config::default();
    let mut s = Session::new(planner(&cfg), &cfg, Some(id("a"))).unwrap();
    let now = 10 * u64::from(SR);
    s.update(now, 0);
    (s, now)
}

fn next(s: &Session) -> TrackId {
    s.plan().steps[0].track
}

#[test]
fn a_taken_song_comes_next_as_a_nudge() {
    let (mut s, now) = fresh();
    let pick = next(&s);
    let other = s
        .shortlist(0)
        .unwrap()
        .entries
        .iter()
        .map(|e| e.step.track)
        .find(|t| *t != pick)
        .expect("a second candidate");
    let ack = send(&mut s, CommandKind::Take(other), now);
    assert!(ack.accepted && ack.message.starts_with("next: "), "{ack:?}");
    assert!(ack.effective_at_s.is_some());
    assert_eq!(next(&s), other);
    assert_eq!(s.cause(0), Cause::Nudge);
    assert_eq!(s.last_steer().map(|x| x.0), Some(pick));
    s.check().unwrap();
}

#[test]
fn a_vetoed_song_is_not_chosen_within_its_window() {
    let (mut s, now) = fresh();
    let pick = next(&s);
    let ack = send(&mut s, CommandKind::Veto(None), now);
    assert!(
        ack.accepted && ack.message.starts_with("instead: "),
        "{ack:?}"
    );
    let order = s.plan().order();
    assert!(
        !order.contains(&pick),
        "vetoed song still planned: {order:?}"
    );
    // Replans keep it out.
    s.update(now + u64::from(SR), 0);
    assert!(!s.plan().order().contains(&pick));
    // A request for it still plays it.
    let ack = send(&mut s, CommandKind::PlayNext(pick), now + u64::from(SR));
    assert!(ack.accepted, "{ack:?}");
    assert_eq!(next(&s), pick);
    s.check().unwrap();
}

#[test]
fn a_technique_is_used_or_refused_never_replaced() {
    let (mut s, now) = fresh();
    let current = s.plan().steps[0].transition.template;
    let wanted = [
        TemplateKind::EchoOut,
        TemplateKind::PlainCrossfade,
        TemplateKind::CutOnOne,
        TemplateKind::FilterFade,
    ]
    .into_iter()
    .find(|t| *t != current)
    .unwrap();
    let ack = send(&mut s, CommandKind::Technique(wanted), now);
    if ack.accepted {
        assert_eq!(s.plan().steps[0].transition.template, wanted);
        assert_eq!(s.cause(0), Cause::Nudge);
        // It holds through a replan.
        s.update(now + u64::from(SR), 0);
        assert_eq!(s.plan().steps[0].transition.template, wanted);
    } else {
        assert!(ack.message.contains("it allows"), "{ack:?}");
        assert_eq!(s.plan().steps[0].transition.template, current);
    }
    // Something the pair cannot do is refused with what it allows.
    let ack = send(
        &mut s,
        CommandKind::Technique(TemplateKind::TempoRampBlend),
        now,
    );
    if !ack.accepted {
        assert!(ack.message.contains("it allows"), "{ack:?}");
    }
    s.check().unwrap();
}

#[test]
fn steering_survives_a_restart() {
    let cfg = Config::default();
    let (mut s, now) = fresh();
    let pick = next(&s);
    assert!(send(&mut s, CommandKind::Veto(None), now).accepted);
    let snap: Snapshot =
        serde_json::from_str(&serde_json::to_string(&s.snapshot(now)).unwrap()).unwrap();
    assert!(snap.vetoes.iter().any(|(t, _)| *t == pick));
    let mut r = Session::resume(planner(&cfg), &cfg, &snap).unwrap();
    r.update(0, 0);
    assert!(!r.plan().order().contains(&pick));
}

/// The style (TX-10, ADR 0036): set by a command, refused outside 0 to 1, said in the
/// status, kept in the snapshot and back after a restart.
#[test]
fn the_style_is_set_kept_and_restored() {
    use dj_server::StyleValue;
    let cfg = Config::default();
    let (mut s, now) = fresh();
    assert_eq!(s.style_value(), cfg.planner.variety.style);
    let ack = send(&mut s, CommandKind::Style(StyleValue(1.5)), now);
    assert!(!ack.accepted, "{ack:?}");
    let ack = send(&mut s, CommandKind::Style(StyleValue(0.0)), now);
    assert!(ack.accepted, "{ack:?}");
    assert_eq!(s.style_value(), 0.0);
    assert_eq!(s.status(now).style, 0.0);
    s.check().unwrap();
    let snap: Snapshot =
        serde_json::from_str(&serde_json::to_string(&s.snapshot(now)).unwrap()).unwrap();
    assert_eq!(snap.style, Some(0.0));
    let r = Session::resume(planner(&cfg), &cfg, &snap).unwrap();
    assert_eq!(r.style_value(), 0.0);
}
