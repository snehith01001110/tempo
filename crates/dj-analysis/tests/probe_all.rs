//! Prints every acceptance metric for every fixture (run with `--ignored --nocapture`;
//! `PROBE_MODE=small` or `full` uses Beat This!, `PROBE_ONLY=<name>` filters).
#![allow(clippy::unwrap_used, clippy::print_stdout)]
mod support;

use dj_core::config::BeatTrackerChoice;

#[test]
#[ignore]
fn probe_all() {
    let modes: Vec<(bool, BeatTrackerChoice)> = match std::env::var("PROBE_MODE").as_deref() {
        Ok("small") => vec![(true, BeatTrackerChoice::BeatThisSmall)],
        Ok("full") => vec![(true, BeatTrackerChoice::BeatThisFull)],
        _ => vec![(false, BeatTrackerChoice::Dsp)],
    };
    let only = std::env::var("PROBE_ONLY").ok();
    for (with_models, choice) in modes {
        let mut analyzer = support::analyzer(with_models, choice);
        let mut fails = 0;
        for spec in dj_fixtures::catalog() {
            if only
                .as_ref()
                .is_some_and(|o| !spec.name.contains(o.as_str()))
            {
                continue;
            }
            let r = dj_fixtures::render(&spec);
            let a = support::analyze(&mut analyzer, &r);
            if a.grid.is_none() {
                println!("{:24} NO GRID", spec.name);
                fails += 1;
                continue;
            }
            let e = support::evaluate(&a, &r.truth, !with_models);
            if !e.passes() {
                fails += 1;
            }
            println!("{}", e.line());
        }
        println!("failures: {fails}");
    }
}
