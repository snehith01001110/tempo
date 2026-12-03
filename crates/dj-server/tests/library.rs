//! The library as the API lists it: analysed, beatless and failed tracks (M7, UI-04).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dj_core::analysis::MixCapability;
use dj_core::config::Config;
use dj_planner::Planner;
use dj_server::library_tracks;
use support::*;

#[test]
fn every_track_is_listed_with_what_is_known_about_it() {
    let (a, _) = track("a", 124.0, 9, 0.4);
    let (mut beatless, _) = track("beatless", 120.0, 4, 0.3);
    let (mut failed, _) = track("failed", 126.0, 2, 0.6);
    {
        let mut analysis = (*beatless.analysis.take().unwrap()).clone();
        analysis.grid = None;
        beatless.analysis = Some(std::sync::Arc::new(analysis));
    }
    failed.analysis = None;
    let tracks = vec![failed.clone(), a.clone(), beatless.clone()];
    let planner = Planner::new(tracks.clone(), &Config::default());
    let names = |id| {
        if id == a.id {
            "a".to_owned()
        } else if id == beatless.id {
            "beatless".to_owned()
        } else {
            "failed".to_owned()
        }
    };
    let listed = library_tracks(&tracks, &planner, names);

    let names: Vec<&str> = listed.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["a", "beatless", "failed"], "ordered by name");

    let full = &listed[0];
    assert_eq!(full.id, a.id.to_string());
    assert!((full.bpm.unwrap() - 124.0).abs() < 0.5, "{full:?}");
    assert!(full.key.is_some() && full.key_code.is_some(), "{full:?}");
    // A minor (tonic 9), in Open Key notation.
    assert_eq!(full.key.as_deref(), Some("Am"));
    assert_eq!(full.key_code.as_deref(), Some("1m"));
    assert_eq!(full.key_notation, dj_server::KeyNotation::OpenKey);
    assert_eq!(full.energy, Some(0.4));
    assert_eq!(full.capability, MixCapability::Full);

    let beatless = &listed[1];
    assert_eq!(beatless.bpm, None, "no grid, no tempo");
    assert!(
        beatless.energy.is_some(),
        "the rest of the analysis is kept"
    );
    assert_ne!(beatless.capability, MixCapability::Full);

    let failed = &listed[2];
    assert_eq!(
        (failed.bpm, failed.key.as_deref(), failed.energy),
        (None, None, None)
    );
    assert_eq!(failed.capability, MixCapability::PlainCrossfadeOnly);
    assert!(failed.duration_s > 0.0, "length is known from decoding");
}
