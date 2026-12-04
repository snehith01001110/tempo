//! TX-04 (ADR 0034): an audition renders a candidate through the offline engine the same way
//! every time, and measures it as the whole-set audit would.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::collections::HashMap;
use std::sync::Arc;

use dj_analysis::Analyzer;
use dj_audit::audition::{Auditioner, Limits, Mode};
use dj_core::config::{BeatTrackerChoice, Config};
use dj_core::decode::DecodedAudio;
use dj_core::ids::{Digest, TrackId};
use dj_engine::{EngineError, TrackBuffer};
use dj_planner::{PlanTrack, Planner, SetState};

struct Song {
    id: TrackId,
    audio: Arc<TrackBuffer>,
    track: PlanTrack,
}

fn song(name: &str, config: &Config) -> Song {
    let spec = dj_fixtures::find(name).unwrap();
    let r = dj_fixtures::render(&spec);
    let id = TrackId(Digest::of_bytes(name.as_bytes()));
    let decoded = DecodedAudio {
        sample_rate_hz: r.truth.sample_rate_hz,
        channels: vec![r.left.clone(), r.right.clone()],
        gapless_trimmed: true,
        codec: "pcm".to_owned(),
    };
    let mut analyzer = Analyzer::new(config.analysis.clone(), None);
    let (analysis, _) = analyzer
        .analyze_decoded(&decoded, Default::default(), id, "fixture")
        .unwrap();
    let duration_s = r.left.len() as f64 / f64::from(r.truth.sample_rate_hz);
    Song {
        id,
        audio: Arc::new(TrackBuffer::from_decoded(&decoded, config.engine.sample_rate_hz).unwrap()),
        track: PlanTrack {
            id,
            analysis: Some(Arc::new(analysis)),
            duration_s,
            has_stems: false,
            vocal_lines: None,
        },
    }
}

#[test]
fn a_candidate_rendered_twice_gives_the_same_bits_and_scorecard() {
    let mut config = Config::default();
    config.analysis.beat_tracker = BeatTrackerChoice::Dsp;
    config.analysis.stems.system_activity = false;
    let songs = [
        song("house_124_am", &config),
        song("house_48k_124", &config),
    ];
    let planner = Planner::new(songs.iter().map(|s| s.track.clone()).collect(), &config);
    let media: HashMap<TrackId, Arc<TrackBuffer>> =
        songs.iter().map(|s| (s.id, Arc::clone(&s.audio))).collect();
    let analyses = songs
        .iter()
        .map(|s| (s.id, s.track.analysis.clone().unwrap()))
        .collect();
    let lines = HashMap::new();
    let plan = planner.begin(Some(songs[0].id)).unwrap();
    let state = SetState {
        history: vec![plan.first],
        current_pitch: 0,
        current_free_from_s: plan.first_start_s,
        set_length: 2,
        recent: Vec::new(),
        seed: dj_planner::seed_of(plan.first),
    };
    let step = planner.next(&state).unwrap();
    let mut loads = 0;
    let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
        loads += 1;
        media
            .get(&id)
            .cloned()
            .ok_or_else(|| EngineError::Load(format!("{id}")))
    };
    let mut first = Auditioner::new(&config, &analyses, &lines);
    let a = first
        .render(&planner, &plan, &step, &mut load)
        .unwrap()
        .unwrap();
    // A second auditioner, from nothing: the same bits, the same numbers.
    let mut second = Auditioner::new(&config, &analyses, &lines);
    let b = second
        .render(&planner, &plan, &step, &mut load)
        .unwrap()
        .unwrap();
    assert_eq!(a.digest, b.digest);
    assert_eq!(a.scorecard, b.scorecard);
    // And again with the songs already held: still the same.
    let c = first
        .render(&planner, &plan, &step, &mut load)
        .unwrap()
        .unwrap();
    assert_eq!(a.digest, c.digest);
    assert_eq!(a.scorecard, c.scorecard);
    println!(
        "{} rendered: hole {:.2} LU, jump {:.2} dB, failures {:?}",
        step.transition.variant(),
        a.scorecard.hole_lu,
        a.scorecard.jump_db,
        a.scorecard.failures
    );
    // A synced blend, through the time-stretcher: the same bits too.
    let blend = planner
        .techniques(&state, songs[1].id)
        .unwrap()
        .into_iter()
        .find(|s| {
            matches!(
                s.transition.tempo,
                dj_core::transition::TempoPlan::Synced { .. }
            )
        })
        .expect("the two house fixtures can be beat-matched");
    let x = first
        .render(&planner, &plan, &blend, &mut load)
        .unwrap()
        .unwrap();
    let y = second
        .render(&planner, &plan, &blend, &mut load)
        .unwrap()
        .unwrap();
    assert_eq!(x.digest, y.digest);
    assert_eq!(x.scorecard, y.scorecard);
    println!(
        "{} rendered: hole {:.2} LU, jump {:.2} dB, failures {:?}",
        blend.transition.variant(),
        x.scorecard.hole_lu,
        x.scorecard.jump_db,
        x.scorecard.failures
    );
    // A whole audition settles on a candidate it measured.
    let outcome = first
        .audition(
            &planner,
            &plan,
            &state,
            &step,
            Limits::of(&config),
            &mut load,
        )
        .unwrap();
    assert_eq!(outcome.mode, Mode::Auditioned);
    let chosen = outcome.chosen.unwrap();
    assert!(outcome.tried[chosen].rendered.is_some());
    assert_eq!(outcome.step, outcome.tried[chosen].step);
    assert!(
        loads <= 4,
        "each song is loaded once per auditioner ({loads})"
    );
}
