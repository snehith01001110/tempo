//! M4 acceptance: live session behaviour against a mock device clock.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_core::ids::TrackId;
use dj_core::transition::TemplateKind;
use dj_server::{CommandKind, Session};
use support::*;

/// Largest sample-to-sample step in `x`.
fn max_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// The transition the session placed to start at `at`.
fn transition_at(rig: &Rig, at: f64) -> dj_planner::PlacedTransition {
    rig.session
        .compiled()
        .transitions
        .iter()
        .find(|t| (t.start_s - at).abs() < 1e-6)
        .unwrap()
        .clone()
}

/// Plays through `t` and checks it never hard-cut or went silent.
fn plays_through_cleanly(rig: &mut Rig, t: &dj_planner::PlacedTransition, now_s: f64) {
    let from = rig.played.len();
    rig.run((t.end_s - now_s) + 5.0);
    // No hard cut: the largest sample step stays far below a pad cut mid-cycle (about 0.12).
    let step = max_step(&rig.played[from..]);
    println!("largest sample step through the skip: {step:.4}");
    assert!(step < 0.05, "{step}");
    assert_eq!(rig.ctl.status().xruns, 0);
    assert_eq!(rig.ctl.status().resyncs, 0);
    assert!(
        rig.max_quiet < u64::from(SR),
        "silence of {} samples",
        rig.max_quiet
    );
    rig.session.check().unwrap();
}

#[test]
fn skip_leaves_at_a_good_moment_within_the_wait_and_never_hard_cuts() {
    let mut rig = Rig::new();
    rig.run(40.0);
    assert!(rig.session.status(rig.now()).transition.is_none());
    let now_s = rig.now() as f64 / f64::from(SR);
    let ack = rig.command(CommandKind::Skip);
    assert!(ack.accepted, "{ack:?}");
    assert!(ack.message.starts_with("skipping: "), "{}", ack.message);
    let bound = now_s + 0.5 + rig.cfg.planner.requests.skip_max_wait_s + 1e-3;
    let at = ack.effective_at_s.unwrap();
    println!(
        "skip at {now_s:.2} s takes effect at {at:.2} s ({})",
        ack.message
    );
    assert!(at <= bound, "{at} > {bound}");
    let t = transition_at(&rig, at);
    println!(
        "template {:?}, outgoing fades over {:.2} s",
        t.template,
        t.outgoing_end_s - t.start_s
    );
    plays_through_cleanly(&mut rig, &t, now_s);
}

#[test]
fn a_stay_longer_than_the_song_never_puts_the_skip_after_its_end() {
    // GW-05: the 3-hour soak went quiet for 18 s when a skip's minimum stay reached past the
    // end of a 25 s song: the whole window lay after the song, the plain crossfade was placed
    // there, and nothing sounded in between (the dead-air guard waits for a pending skip).
    let mut rig = Rig::with(|planner, cfg| {
        let mut cfg = cfg.clone();
        cfg.planner.requests.skip_min_stay_s = 600.0;
        Session::new(planner, &cfg, Some(id("a"))).unwrap()
    });
    rig.run(40.0);
    let now_s = rig.now() as f64 / f64::from(SR);
    let ack = rig.command(CommandKind::Skip);
    assert!(ack.accepted, "{ack:?}");
    let at = ack.effective_at_s.unwrap();
    let t = transition_at(&rig, at);
    let end = rig
        .session
        .planner()
        .track(id("a"))
        .unwrap()
        .audible_end_s();
    println!(
        "skip at {now_s:.2} s takes effect at {at:.2} s, {:?}; the song's audio ends at {end:.2} s",
        t.template
    );
    assert!(
        t.outgoing_end_s <= end + 1e-3,
        "{} > {end}",
        t.outgoing_end_s
    );
    plays_through_cleanly(&mut rig, &t, now_s);
}

#[test]
fn skip_during_a_tempo_ramps_lead_in_never_leaves_a_gap() {
    // GW-05: the 12-hour soak went quiet for 4.2 s when a skip came while a tempo-ramp blend
    // was ramping the outgoing track before the incoming one entered: the outgoing track was
    // cut within eight beats, and the incoming one only began at its entry point.
    let mut lib = library();
    lib.push(track("k", 134.0, 9, 0.6));
    let mut rig = Rig::with_library(lib, |planner, cfg| {
        Session::new(planner, cfg, Some(id("a"))).unwrap()
    });
    rig.run(2.0);
    assert!(rig.command(CommandKind::PlayNext(id("k"))).accepted);
    let ack = rig.command(CommandKind::Technique(TemplateKind::TempoRampBlend));
    assert!(ack.accepted, "{ack:?}");
    let t = rig
        .session
        .compiled()
        .transitions
        .iter()
        .find(|t| t.to == id("k"))
        .unwrap()
        .clone();
    assert_eq!(t.template, TemplateKind::TempoRampBlend);
    let k_starts = rig
        .session
        .compiled()
        .timeline
        .clips
        .iter()
        .find(|c| c.media.track_id == id("k"))
        .and_then(|c| c.warp.span())
        .unwrap()
        .0 as f64
        / f64::from(SR);
    println!(
        "ramp blend from {:.2} s; k enters at {k_starts:.2} s; a out at {:.2} s",
        t.start_s, t.outgoing_end_s
    );
    assert!(k_starts > t.start_s + 2.0, "no lead-in to skip during");
    // Into the lead-in, then skip.
    let now_s = rig.now() as f64 / f64::from(SR);
    rig.run(t.start_s - now_s + 0.5);
    assert!(rig.session.status(rig.now()).transition.is_some());
    let ack = rig.command(CommandKind::Skip);
    assert!(ack.accepted, "{ack:?}");
    println!("{}", ack.message);
    let from = rig.played.len();
    rig.run(t.end_s - t.start_s + 5.0);
    assert!(
        rig.max_quiet < u64::from(SR) / 2,
        "silence of {:.2} s",
        rig.max_quiet as f64 / f64::from(SR)
    );
    assert!(max_step(&rig.played[from..]) < 0.05);
    assert_eq!(rig.session.status(rig.now()).errors, 0);
    rig.session.check().unwrap();
}

#[test]
fn skip_in_an_echo_tail_keeps_the_song_that_has_just_arrived() {
    // TX-12: an echo-out's repeats ring after the outgoing song is out. A skip pressed then is
    // about the song that is leaving, not the one that has just arrived; it used to fall
    // through to the new song and leave it after its minimum stay.
    let mut rig = Rig::new();
    rig.run(2.0);
    assert!(rig.command(CommandKind::PlayNext(id("b"))).accepted);
    let ack = rig.command(CommandKind::Technique(TemplateKind::EchoOut));
    assert!(ack.accepted, "{ack:?}");
    let echo = rig
        .session
        .compiled()
        .transitions
        .iter()
        .find(|t| t.to == id("b"))
        .unwrap()
        .clone();
    assert_eq!(echo.template, TemplateKind::EchoOut);
    assert!(
        echo.end_s > echo.outgoing_end_s + 1.0,
        "no tail to skip in: out at {:.2} s, over at {:.2} s",
        echo.outgoing_end_s,
        echo.end_s
    );
    // Into the tail: the outgoing song is out, its repeats still ring.
    let now_s = rig.now() as f64 / f64::from(SR);
    let press = (echo.outgoing_end_s + echo.end_s) / 2.0;
    rig.run(press - now_s);
    let now = rig.now();
    assert!(rig.session.status(now).transition.is_none());
    let after_b = |rig: &Rig| {
        rig.session
            .compiled()
            .transitions
            .iter()
            .find(|t| t.from == id("b"))
            .map(|t| (t.to, t.start_s))
    };
    let before = after_b(&rig);
    let ack = rig.command(CommandKind::Skip);
    println!(
        "echo-out {:.2} to {:.2} s, out at {:.2} s; skip at {:.2} s: {}",
        echo.start_s,
        echo.end_s,
        echo.outgoing_end_s,
        rig.now() as f64 / f64::from(SR),
        ack.message
    );
    assert!(ack.accepted, "{ack:?}");
    assert!(
        ack.message.starts_with("transition already finishing"),
        "{}",
        ack.message
    );
    // The answer says when the tail ends (TX-13): from then a skip is about the new song.
    let at = ack.effective_at_s.expect("the tail's end");
    assert!(
        (at - echo.end_s).abs() < 1e-6,
        "{at} against {}",
        echo.end_s
    );
    assert!(rig.session.status(rig.now()).pending_skip.is_none());
    assert_eq!(rig.session.status(rig.now()).current, id("b"));
    assert_eq!(after_b(&rig), before, "the song that arrived was skipped");
    // Once the tail is over, a skip is about the new song again.
    rig.run(echo.end_s - press + 1.0);
    let ack = rig.command(CommandKind::Skip);
    assert!(ack.message.starts_with("skipping: "), "{}", ack.message);
    rig.run(5.0);
    assert_eq!(rig.ctl.status().xruns, 0);
    assert_eq!(rig.session.status(rig.now()).errors, 0);
    rig.session.check().unwrap();
}

#[test]
fn a_play_next_during_a_skip_keeps_the_song_the_skip_was_going_to() {
    // TX-12: the soak with skips on real music lost a request. A skip takes its song from the
    // head of the queue; a play_next pressed while the skip was pending moved the skip to the
    // new song and dropped the old one, which a play_soon had asked for.
    for within in [0, 1] {
        let mut rig = Rig::new();
        rig.run(40.0);
        // `within` 0: play_next, no deadline; 1: play_soon, due as the next song.
        let ack = rig.command(if within == 0 {
            CommandKind::PlayNext(id("c"))
        } else {
            CommandKind::PlaySoon {
                track: id("c"),
                within: Some(within),
            }
        });
        assert!(ack.accepted, "{ack:?}");
        let ack = rig.command(CommandKind::Skip);
        assert!(ack.message.starts_with("skipping: "), "{}", ack.message);
        assert_eq!(
            rig.session.status(rig.now()).pending_skip.map(|p| p.1),
            Some(id("c"))
        );
        let ack = rig.command(CommandKind::PlayNext(id("d")));
        assert!(ack.accepted, "{ack:?}");
        rig.session.check().unwrap();
        let order = rig.session.plan().order();
        let at = |t: TrackId| order.iter().position(|x| *x == t).unwrap();
        println!(
            "within {within}: {}; d at {}, c at {}",
            ack.message,
            at(id("d")),
            at(id("c"))
        );
        if within == 1 {
            // Its deadline is the next song: the skip keeps it, d follows.
            assert!(at(id("c")) < at(id("d")));
        } else {
            assert!(at(id("d")) < at(id("c")));
        }
        rig.run(200.0);
        rig.session.check().unwrap();
        assert!(rig.session.plan().order().contains(&id("c")));
    }
}

#[test]
fn skipping_again_means_sooner_and_a_third_time_nothing_new() {
    let mut rig = Rig::new();
    rig.run(40.0);
    let now_s = rig.now() as f64 / f64::from(SR);
    let first = rig.command(CommandKind::Skip);
    assert!(first.accepted, "{first:?}");
    let second = rig.command(CommandKind::Skip);
    assert!(second.accepted, "{second:?}");
    assert!(second.message.starts_with("sooner: "), "{}", second.message);
    let at = second.effective_at_s.unwrap();
    let period = 60.0 / 124.0;
    let bound = now_s + 0.5 + f64::from(rig.cfg.planner.requests.skip_max_wait_beats) * period;
    println!(
        "first: {:?} at {:?}; sooner: {} at {at:.2} s (bound {bound:.2} s)",
        first.message, first.effective_at_s, second.message
    );
    assert!(at <= bound + 1e-3, "{at} > {bound}");
    assert!(at <= first.effective_at_s.unwrap() + 1e-6);
    let t = transition_at(&rig, at);
    assert_ne!(t.template, TemplateKind::CutOnOne, "sooner never cuts");
    let third = rig.command(CommandKind::Skip);
    assert!(
        third.message.contains("already sooner"),
        "{}",
        third.message
    );
    assert_eq!(third.effective_at_s, Some(at));
    plays_through_cleanly(&mut rig, &t, now_s);
}

#[test]
fn skip_during_a_transition_shortens_it() {
    let mut rig = Rig::new();
    // Run until a transition is under way with plenty of it left.
    let mut guard = 0;
    loop {
        rig.run(0.5);
        let now = rig.now();
        if let Some((_, _, _, out_end)) = rig.session.status(now).transition
            && out_end - now as f64 / f64::from(SR) > 10.0
        {
            break;
        }
        guard += 1;
        assert!(guard < 2_000, "no transition found");
    }
    let now = rig.now();
    let before = rig.session.status(now).transition.unwrap();
    let ack = rig.command(CommandKind::Skip);
    assert!(ack.accepted, "{ack:?}");
    let after = rig
        .session
        .compiled()
        .transitions
        .iter()
        .find(|t| t.to == before.2)
        .unwrap()
        .clone();
    let now_s = now as f64 / f64::from(SR);
    let max = f64::from(rig.cfg.planner.requests.skip_compress_max_beats) * (60.0 / 122.0);
    println!(
        "{:?}: outgoing was out at {:.2} s, now at {:.2} s (skip at {now_s:.2} s)",
        before.0, before.3, after.outgoing_end_s
    );
    assert!(after.outgoing_end_s < before.3 - 1.0);
    assert!(after.outgoing_end_s <= now_s + 0.5 + max + 1e-3);
    let from = rig.played.len();
    rig.run(after.end_s - now_s + 4.0);
    let step = max_step(&rig.played[from..]);
    println!("largest sample step through the shortened transition: {step:.4}");
    assert!(step < 0.05, "{step}");
    assert_eq!(rig.ctl.status().xruns, 0);
    assert!(
        rig.max_quiet < u64::from(SR),
        "silence of {} samples",
        rig.max_quiet
    );
    rig.session.check().unwrap();
}

/// A small deterministic generator.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

#[test]
fn commands_in_any_state_leave_the_session_valid() {
    // Fifteen seeds were run while developing; two run here to bound CI time.
    for seed in [7, 42] {
        random_commands(seed);
    }
}

#[test]
fn commands_while_the_pool_grows_and_shrinks_leave_the_session_valid() {
    // PF-03: the set starts on six tracks, the rest arrive, tracks leave and come back.
    for seed in [3, 11] {
        random_commands_with_pool(seed, true);
    }
}

fn random_commands(seed: u64) {
    random_commands_with_pool(seed, false);
}

fn random_commands_with_pool(seed: u64, pool_changes: bool) {
    let all: Vec<dj_planner::PlanTrack> = library().into_iter().map(|(t, _)| t).collect();
    let mut known: Vec<dj_planner::PlanTrack> = if pool_changes {
        all[..6].to_vec()
    } else {
        all.clone()
    };
    let start = known.clone();
    let mut rig = Rig::with(move |_, cfg| {
        Session::new(dj_planner::Planner::new(start, cfg), cfg, Some(id("a"))).unwrap()
    });
    let mut gone: Vec<dj_core::ids::TrackId> = Vec::new();
    let mut pool_events = 0;
    rig.capture = false;
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    let mut rng = Lcg(seed);
    let mut deadlines: Vec<(dj_core::ids::TrackId, usize)> = Vec::new();
    let mut commands = 0;
    // About 20 minutes of set time, a command every 2 to 40 seconds.
    while rig.now() < 20 * 60 * u64::from(SR) {
        rig.run(2.0 + (rng.next() % 38) as f64);
        let now = rig.now();
        let played_before =
            rig.session.plan().order().len() - rig.session.status(now).upcoming.len();
        let track = id(names[(rng.next() % 10) as usize]);
        if pool_changes && rng.next().is_multiple_of(3) {
            // One arrives (in order), one leaves, or one comes back.
            let now = rig.now();
            let (added, removed) = if known.len() < all.len() {
                let t = all[known.len()].clone();
                known.push(t.clone());
                (vec![t.id], Vec::new())
            } else if !gone.is_empty() && rng.next().is_multiple_of(2) {
                (vec![gone.remove(0)], Vec::new())
            } else if known.len() - gone.len() > 4 && !gone.contains(&track) {
                gone.push(track);
                (Vec::new(), vec![track])
            } else {
                (Vec::new(), Vec::new())
            };
            let ack = rig
                .session
                .library_changed(known.clone(), added, removed, now);
            assert!(ack.accepted, "{ack:?}");
            pool_events += 1;
            rig.sync();
            rig.session
                .check()
                .unwrap_or_else(|e| panic!("after a pool change: {e}"));
            continue;
        }
        let kind = match rng.next() % 5 {
            0 => CommandKind::PlayNext(track),
            1 => CommandKind::PlaySoon {
                track,
                within: Some(1 + (rng.next() % 3) as u32),
            },
            2 | 3 => CommandKind::Skip,
            _ => CommandKind::Status,
        };
        let ack = rig.command(kind.clone());
        commands += 1;
        if let (CommandKind::PlaySoon { track, within }, true) = (&kind, ack.accepted) {
            deadlines.push((*track, played_before - 1 + within.unwrap() as usize));
        }
        rig.session
            .check()
            .unwrap_or_else(|e| panic!("after {kind:?}: {e}"));
    }
    rig.run(30.0);
    let order = rig.session.plan().order();
    for (track, deadline) in &deadlines {
        let pos = order.iter().position(|t| t == track);
        if let Some(pos) = pos {
            assert!(
                pos <= *deadline,
                "deadline missed: at {pos}, due by {deadline}"
            );
        }
    }
    let status = rig.ctl.status();
    // A track that left the folder is not chosen while it is gone (it may have been committed
    // before it left).
    println!(
        "{commands} commands, {pool_events} pool changes, {} tracks, revision {}, xruns {}, resyncs {}, longest quiet {:.2} s, errors {}",
        order.len(),
        status.revision,
        status.xruns,
        status.resyncs,
        rig.max_quiet as f64 / f64::from(SR),
        rig.session.status(rig.now()).errors
    );
    assert_eq!(status.xruns, 0);
    assert_eq!(status.resyncs, 0);
    assert_eq!(rig.session.status(rig.now()).errors, 0);
    assert!(rig.max_quiet < 2 * u64::from(SR));
}
