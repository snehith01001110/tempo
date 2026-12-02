//! The mix map against fixture truth (TR-08): how songs end and open.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_core::analysis::{Ending, IntroKind};
use dj_core::config::BeatTrackerChoice;
use dj_fixtures::IntroKind as TruthIntro;

/// A detected fade-out starts within this many bars of the truth.
const FADE_TOLERANCE_BARS: f64 = 1.0;

#[test]
fn endings_and_intros_match_the_truth() {
    let with_models = support::models_dir().is_some();
    let mut analyzer = support::analyzer(with_models, BeatTrackerChoice::BeatThisSmall);
    let mut wrong = Vec::new();
    for spec in dj_fixtures::catalog() {
        let r = dj_fixtures::render(&spec);
        let a = support::analyze(&mut analyzer, &r);
        let Some(map) = a.mix_map.as_ref() else {
            continue;
        };
        let bar_s = 240.0 / r.truth.bpm;
        let ending_ok = match (r.truth.fade_out_start_s, map.ending) {
            (Some(t), Ending::FadeOut { start_s }) => {
                (start_s - t).abs() <= FADE_TOLERANCE_BARS * bar_s
            }
            (Some(_), _) => false,
            (None, Ending::FadeOut { .. }) => false,
            (None, _) => true,
        };
        let intro_ok = matches!(
            (r.truth.intro_kind, map.intro),
            (TruthIntro::Beatless, IntroKind::Beatless)
                | (TruthIntro::DrumsOnly, IntroKind::DrumsOnly)
                | (TruthIntro::FullBand, IntroKind::FullBand)
                | (TruthIntro::VocalFirst, _)
        );
        println!(
            "{:26} ending {:?} (truth fade {:?}) intro {:?} (truth {:?}) points {} body {:.1}",
            spec.name,
            map.ending,
            r.truth.fade_out_start_s.map(|t| (t * 10.0).round() / 10.0),
            map.intro,
            r.truth.intro_kind,
            map.points.len(),
            map.body_lufs
        );
        if !ending_ok {
            wrong.push(format!("{}: ending", spec.name));
        }
        if !intro_ok {
            wrong.push(format!("{}: intro", spec.name));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
