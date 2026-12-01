//! Prints grid beats against ground truth for one fixture (`GRID_FIXTURE=<name>`).
#![allow(clippy::unwrap_used, clippy::print_stdout)]
mod support;

#[test]
#[ignore]
fn grid_debug() {
    let name = std::env::var("GRID_FIXTURE").unwrap_or_else(|_| "tempo_change_120_128".into());
    let mode = std::env::var("PROBE_MODE").unwrap_or_default();
    let with_models = mode == "small";
    let mut analyzer = support::analyzer(
        with_models,
        dj_core::config::BeatTrackerChoice::BeatThisSmall,
    );
    let r = dj_fixtures::render(&dj_fixtures::find(&name).unwrap());
    let a = support::analyze(&mut analyzer, &r);
    let g = a.grid.unwrap();
    for s in &g.segments {
        println!(
            "segment beats {}..={} bpm {:.3} rms {:.2} line {}",
            s.first_beat, s.last_beat, s.bpm, s.rms_residual_ms, s.constant_tempo
        );
    }
    for tb in r.truth.beats.iter() {
        let nearest = g
            .beats
            .iter()
            .min_by(|x, y| {
                (x.time_s - tb.time_s)
                    .abs()
                    .total_cmp(&(y.time_s - tb.time_s).abs())
            })
            .unwrap();
        let err = (nearest.time_s - tb.time_s) * 1e3;
        if err.abs() > 3.0 {
            println!(
                "bar {:3} beat {} truth {:8.3} grid {:8.3} err {:+7.2} ms w {:.2}",
                tb.bar, tb.beat_in_bar, tb.time_s, nearest.time_s, err, nearest.weight
            );
        }
    }
}

#[test]
#[ignore]
fn key_debug() {
    let name = std::env::var("GRID_FIXTURE").unwrap_or_else(|_| "house_48k_124".into());
    let mut analyzer = support::analyzer(false, dj_core::config::BeatTrackerChoice::Dsp);
    let r = dj_fixtures::render(&dj_fixtures::find(&name).unwrap());
    let a = support::analyze(&mut analyzer, &r);
    println!(
        "{name}: key {:?} conf {:.2}",
        a.key.key.map(|k| k.to_string()),
        a.key.confidence
    );
}
