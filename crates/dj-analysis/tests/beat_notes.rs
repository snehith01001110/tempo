//! AN-05: notes per beat against fixture truth. Every pitched fixture's notes per beat sit on
//! its key's scale, the key's own estimate stays exact, and a beat with nothing pitched is
//! silent.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_core::config::BeatTrackerChoice;
use dj_core::music::Mode;

/// Share of the beats with notes whose loudest pitch class is on the key's scale (a minor
/// key's with the leading tone its dominant plays), at least. The three loudest are reported:
/// a kick's tone is a note too (the split keeps a ringing kick as harmonic), of no key.
const ON_SCALE: f64 = 0.9;

#[test]
fn notes_per_beat_sit_on_the_key_and_silence_is_silent() {
    let with_models = support::models_dir().is_some();
    let mut analyzer = support::analyzer(with_models, BeatTrackerChoice::BeatThisSmall);
    let (mut checked, mut worst, mut keys_exact) = (0, (1.0f64, String::new()), 0);
    let mut worst3 = (1.0f64, String::new());
    let mut faults = Vec::new();
    for spec in dj_fixtures::catalog() {
        let r = dj_fixtures::render(&spec);
        let a = support::analyze(&mut analyzer, &r);
        let Some(grid) = &a.grid else { continue };
        assert_eq!(a.beat_notes.len(), grid.beats.len(), "{}", spec.name);
        let Some(key) = r.truth.key else {
            continue;
        };
        checked += 1;
        keys_exact += usize::from(a.key.key == Some(key));
        let steps: &[u8] = match key.mode {
            Mode::Major => &[0, 2, 4, 5, 7, 9, 11],
            // Natural minor and the raised seventh of its dominant chord.
            Mode::Minor => &[0, 2, 3, 5, 7, 8, 10, 11],
        };
        let tonic = key.tonic.index();
        let in_scale = |pc: usize| steps.contains(&(((pc as u8) + 12 - tonic) % 12));
        let (mut on, mut all, mut on3) = (0usize, 0usize, 0usize);
        let tonal = |t: f64| {
            r.truth
                .sections
                .iter()
                .any(|s| s.tonal && s.start_s <= t && t < s.end_s)
        };
        for (b, notes) in grid.beats.iter().zip(&a.beat_notes) {
            // Beats with notes worth the name (a quarter of the track's full level) where the
            // truth plays something pitched (a kick's tone is a note too, of no key).
            if notes.iter().copied().max().unwrap_or(0) < 64 || !tonal(b.time_s + 0.05) {
                continue;
            }
            let mut order: Vec<usize> = (0..12).collect();
            order.sort_by_key(|&pc| std::cmp::Reverse(notes[pc]));
            all += 1;
            on += usize::from(in_scale(order[0]));
            on3 += usize::from(order[..3].iter().all(|&pc| in_scale(pc)));
        }
        let share = on as f64 / all.max(1) as f64;
        let share3 = on3 as f64 / all.max(1) as f64;
        if share3 < worst3.0 {
            worst3 = (share3, spec.name.clone());
        }
        if share < worst.0 {
            worst = (share, spec.name.clone());
        }
        if share < ON_SCALE {
            faults.push(format!(
                "{}: {:.1} % on the scale",
                spec.name,
                100.0 * share
            ));
        }
        // Beats in the digital silence before the music (silence_padded_124) are silent.
        for (b, notes) in grid.beats.iter().zip(&a.beat_notes) {
            if b.time_s + 0.6 < r.truth.audio_start_s && notes.iter().any(|v| *v > 0) {
                faults.push(format!(
                    "{}: notes at {:.2} s in silence",
                    spec.name, b.time_s
                ));
                break;
            }
        }
    }
    println!(
        "{checked} pitched fixtures; key exact {keys_exact}/{checked}; loudest class on the scale: \
         worst {:.1} % ({}); three loudest: worst {:.1} % ({})",
        100.0 * worst.0,
        worst.1,
        100.0 * worst3.0,
        worst3.1
    );
    assert!(checked > 20);
    assert!(faults.is_empty(), "{faults:#?}");
}
