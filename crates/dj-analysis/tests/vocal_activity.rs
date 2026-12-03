//! Vocal activity from stems.
#![allow(clippy::unwrap_used)]

use dj_analysis::add_vocal_activity;
use dj_core::analysis::{Section, SectionRole};
use dj_core::config::DescriptorConfig;
use dj_core::stems::{Stem, StemAudio};

fn section(start_s: f64, end_s: f64) -> Section {
    Section {
        start_bar: 1,
        bars: 4,
        start_s,
        end_s,
        role: SectionRole::Low,
        energy: 0.5,
        has_beat: true,
        has_bass: true,
        vocal_activity: None,
        boundary_strength: 0.5,
        label: None,
    }
}

#[test]
fn vocal_stem_energy_marks_the_sections_it_sings_in() {
    let sr = 8_000u32;
    let n = (sr * 4) as usize;
    let tone = |hz: f64, amp: f64, from: usize, to: usize| -> Vec<f32> {
        (0..n)
            .map(|i| {
                if i >= from && i < to {
                    (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(sr)).sin())
                        as f32
                } else {
                    0.0
                }
            })
            .collect()
    };
    let half = n / 2;
    let stems = StemAudio {
        sample_rate_hz: sr,
        stems: vec![
            (Stem::Drums, vec![tone(60.0, 0.5, 0, n)]),
            // Quiet bleed in the first half (1 % of the energy), a full vocal in the second.
            (
                Stem::Vocals,
                vec![{
                    let mut v = tone(440.0, 0.05, 0, half);
                    for (i, s) in tone(440.0, 0.5, half, n).into_iter().enumerate() {
                        v[i] += s;
                    }
                    v
                }],
            ),
        ],
    };
    let mut sections = vec![section(0.0, 2.0), section(2.0, 4.0)];
    add_vocal_activity(&mut sections, &stems, &DescriptorConfig::default());
    assert_eq!(sections[0].vocal_activity, Some(0.0));
    assert_eq!(sections[1].vocal_activity, Some(1.0));
    // Without a vocal stem nothing is claimed.
    let mut none = vec![section(0.0, 2.0)];
    let drums_only = StemAudio {
        sample_rate_hz: sr,
        stems: vec![(Stem::Drums, vec![tone(60.0, 0.5, 0, n)])],
    };
    add_vocal_activity(&mut none, &drums_only, &DescriptorConfig::default());
    assert_eq!(none[0].vocal_activity, None);
}
