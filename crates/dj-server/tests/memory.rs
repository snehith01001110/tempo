//! PF-04: the set plans two songs past the one coming in, or one when their decoded audio
//! would not fit `engine.memory.mixes_mb`. Nothing that plays is ever dropped for memory.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_core::config::Config;
use dj_planner::{PlanTrack, Planner};
use dj_server::Session;
use support::{SR, id, library};

fn tracks() -> Vec<PlanTrack> {
    library().into_iter().map(|(t, _)| t).collect()
}

/// Runs the set for `seconds`, as the control loop does; returns the most songs the engine was
/// asked to hold at once, the fewest songs planned ahead seen after the first transition began,
/// and the transitions started.
fn play(cfg: &Config, seconds: f64) -> (usize, usize, usize) {
    let mut session = Session::new(Planner::new(tracks(), cfg), cfg, Some(id("a"))).unwrap();
    let (mut now, until) = (0u64, (seconds * f64::from(SR)) as u64);
    let (mut most, mut fewest_ahead) = (0usize, usize::MAX);
    while now < until {
        session.update(now, 0);
        most = most.max(session.wanted(now).len());
        let started = session
            .compiled()
            .transitions
            .iter()
            .filter(|t| t.start_s * f64::from(SR) <= now as f64)
            .count();
        if started > 0 {
            fewest_ahead = fewest_ahead.min(session.plan().steps.len() - started);
        }
        now += 512;
    }
    let started = session
        .compiled()
        .transitions
        .iter()
        .filter(|t| t.start_s * f64::from(SR) <= now as f64)
        .count();
    assert!(
        session.error_causes().is_empty(),
        "{:?}",
        session.error_causes()
    );
    (most, fewest_ahead, started)
}

#[test]
fn two_songs_ahead_when_they_fit_one_when_they_do_not() {
    let cfg = Config::default();
    let (most, ahead, started) = play(&cfg, 600.0);
    println!(
        "600 MB: at most {most} songs held, {ahead} or more planned ahead, {started} transitions"
    );
    assert_eq!(ahead, 2);
    assert!(started >= 4);

    // Each song is about two minutes (92 MB at 48 kHz for four minutes): three fit in 150 MB,
    // four do not.
    let mut small = Config::default();
    small.engine.memory.mixes_mb = 150;
    small.validate().unwrap();
    let mut session = Session::new(Planner::new(tracks(), &small), &small, Some(id("a"))).unwrap();
    session.update(0, 0);
    assert_eq!(
        session.plan_ahead(),
        2,
        "the opening holds three songs, which fit"
    );
    let (most_small, ahead_small, started_small) = play(&small, 600.0);
    println!(
        "150 MB: at most {most_small} songs held, {ahead_small} or more planned ahead, \
         {started_small} transitions"
    );
    assert_eq!(ahead_small, 1);
    assert!(
        most_small < most,
        "{most_small} songs held, {most} with the default budget"
    );
    // The set plays on as before: a song fewer is planned, nothing is cut short.
    assert_eq!(started_small, started);
}
