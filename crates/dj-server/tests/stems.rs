//! Stems arriving while a set plays (ST-04): an input written to the command log, used from the
//! next replan, never changing what is committed, and replayed to the same set.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_server::CommandKind;
use support::*;

/// Clips with a vocal lane (the vocal handover between two tracks with stems).
fn vocal_clips(rig: &Rig) -> Vec<usize> {
    rig.session
        .compiled()
        .timeline
        .clips
        .iter()
        .enumerate()
        .filter(|(_, c)| c.lanes.stems.as_ref().is_some_and(|s| s.vocals.is_some()))
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn stems_arriving_mid_set_are_used_from_the_next_replan_and_the_log_replays() {
    let all: Vec<_> = library().iter().map(|(t, _)| t.id).collect();
    let mut rig = Rig::new();
    rig.run(40.0);
    assert!(vocal_clips(&rig).is_empty(), "no stems yet");
    let committed_before = rig
        .session
        .compiled()
        .transitions
        .iter()
        .filter(|t| t.start_s <= 40.0 + 2.0)
        .count();
    let clips_before = rig.session.compiled().timeline.clips.clone();
    let at = rig.now();
    let ack = rig.command(CommandKind::StemsReady(all.clone()));
    assert!(ack.accepted, "{ack:?}");
    assert!(ack.message.contains("10 tracks"), "{ack:?}");
    // Committed clips do not change under the engine.
    for (old, new) in clips_before
        .iter()
        .zip(&rig.session.compiled().timeline.clips)
        .take(committed_before + 1)
    {
        assert_eq!(old.media, new.media);
    }
    rig.run(600.0);
    let with_vocals = vocal_clips(&rig);
    println!(
        "{} clips, {} with a vocal lane after stems arrived at {:.1} s",
        rig.session.compiled().timeline.clips.len(),
        with_vocals.len(),
        at as f64 / f64::from(SR)
    );
    assert!(!with_vocals.is_empty(), "stems are used after they arrive");
    // Saying it again changes nothing.
    let again = rig.command(CommandKind::StemsReady(all));
    assert!(again.message.contains("0 tracks"), "{again:?}");
    rig.session.check().unwrap();

    // Replaying the log at the same output times gives the same set.
    let log = rig.session.log().to_vec();
    let mut replay = Rig::new();
    replay.run(40.0);
    assert_eq!(replay.now(), at);
    assert!((log[0].at_s - at as f64 / f64::from(SR)).abs() < 1e-9);
    replay.session.command(log[0].command.clone(), replay.now());
    replay.run(600.0);
    replay.session.command(log[1].command.clone(), replay.now());
    assert_eq!(
        replay.session.compiled().timeline,
        rig.session.compiled().timeline
    );
    assert_eq!(replay.session.plan(), rig.session.plan());
}
