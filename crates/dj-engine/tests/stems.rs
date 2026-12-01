//! Stem playback: a deck plays gain-weighted stems when its clip has stem lanes and the
//! track's stems are loaded, the mix otherwise.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use common::*;
use dj_core::stems::{Stem, StemAudio};
use dj_core::timeline::{AutomationLane, CurveShape, DeckLanes, LanePoint, StemLanes};
use dj_engine::{MediaLibrary, StemBuffers, TrackBuffer, render};

/// Level of `hz` in `x` (Goertzel): half the tone's peak amplitude.
fn level(x: &[f32], hz: f64, sr: u32) -> f64 {
    let w = 2.0 * std::f64::consts::PI * hz / f64::from(sr);
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s0 = f64::from(v) + c * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = s1 * s1 + s2 * s2 - c * s1 * s2;
    (2.0 * power).sqrt() / x.len() as f64 / std::f64::consts::SQRT_2
}

fn tone(sr: u32, hz: f64, amp: f64, seconds: f64) -> Vec<f32> {
    (0..(seconds * f64::from(sr)) as usize)
        .map(|i| (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(sr)).sin()) as f32)
        .collect()
}

#[test]
fn stem_lanes_mute_a_stem_only_when_stems_are_loaded() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let drums = tone(sr, 100.0, 0.3, 6.0);
    let vocals = tone(sr, 440.0, 0.3, 6.0);
    let mix: Vec<f32> = drums.iter().zip(&vocals).map(|(a, b)| a + b).collect();
    let stems = StemBuffers::from_audio(
        &StemAudio {
            sample_rate_hz: sr,
            stems: vec![
                (Stem::Drums, vec![drums.clone(), drums]),
                (Stem::Vocals, vec![vocals.clone(), vocals]),
            ],
        },
        sr,
    )
    .unwrap();
    let mute_vocals = DeckLanes {
        stems: Some(StemLanes {
            vocals: Some(AutomationLane {
                points: vec![LanePoint {
                    at: 0,
                    value: 0.0,
                    shape: CurveShape::Hold,
                }],
            }),
            ..StemLanes::default()
        }),
        ..DeckLanes::default()
    };
    let s = f64::from(sr);
    let frames = 5 * sr as usize;
    let run = |lanes: DeckLanes, ratio: f64, with_stems: bool| {
        let mut media = MediaLibrary::new();
        media.insert(
            id("t"),
            TrackBuffer {
                left: mix.clone(),
                right: mix.clone(),
            },
        );
        if with_stems {
            media.insert_stems(id("t"), stems.clone());
        }
        let t = single_clip(
            sr,
            "t",
            vec![anchor(0, 0.0), anchor(5 * u64::from(sr), 5.0 * s * ratio)],
            lanes,
        );
        let out = render(&cfg, &media, t, Vec::new(), frames).unwrap();
        let body = &out.left[sr as usize..4 * sr as usize];
        (level(body, 100.0, sr), level(body, 440.0, sr))
    };
    let (d, v) = run(DeckLanes::default(), 1.0, true);
    println!("no stem lanes: 100 Hz {d:.3}, 440 Hz {v:.3}");
    assert!(d > 0.1 && v > 0.1, "the mix plays");
    let (d, v) = run(mute_vocals.clone(), 1.0, true);
    println!("vocals muted: 100 Hz {d:.3}, 440 Hz {v:.5}");
    assert!(d > 0.1 && v < 0.002, "vocals muted, drums kept");
    let (d, v) = run(mute_vocals.clone(), 1.02, true);
    println!("vocals muted, stretched 2%: 100 Hz {d:.3}, 440 Hz {v:.5}");
    assert!(d > 0.08 && v < 0.005, "muted on the stretched path too");
    let (d, v) = run(mute_vocals, 1.0, false);
    println!("stem lanes without stems: 100 Hz {d:.3}, 440 Hz {v:.3}");
    assert!(d > 0.1 && v > 0.1, "without stems the lanes are ignored");
}
