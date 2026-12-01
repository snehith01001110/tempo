//! Windowed offline rendering matches rendering everything at once, with bounded memory.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use std::collections::BTreeMap;

use common::*;
use dj_core::timeline::{AutomationLane, CurveShape, DeckLanes, LanePoint};

#[test]
fn windowed_render_is_identical_and_loads_each_track_once() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = f64::from(sr);
    let u = u64::from(sr);
    // Six 40 s tracks, each starting 30 s after the previous one on alternating decks, with a
    // 10 s crossfade; every other one slightly stretched.
    let names: Vec<String> = (0..6).map(|i| format!("t{i}")).collect();
    let mut media = dj_engine::MediaLibrary::new();
    let mut clips = Vec::new();
    for (i, name) in names.iter().enumerate() {
        media.insert(id(name), sine_track(sr, 200.0 + 50.0 * i as f64, 0.3, 40.0));
        let start = 30 * u * i as u64;
        let ratio = if i % 2 == 0 { 1.0 } else { 1.01 };
        let point = |at: u64, value: f32, shape| LanePoint { at, value, shape };
        let points = vec![
            point(start, 0.0, CurveShape::EqualPower),
            point(start + 10 * u, 1.0, CurveShape::Hold),
            point(start + 30 * u, 1.0, CurveShape::EqualPower),
            point(start + 39 * u, 0.0, CurveShape::Hold),
        ];
        clips.push(clip(
            (i % 2) as u8,
            name,
            vec![anchor(start, 0.0), anchor(start + 39 * u, 39.0 * s * ratio)],
            DeckLanes {
                gain: Some(AutomationLane { points }),
                ..DeckLanes::default()
            },
        ));
    }
    let t = timeline(sr, clips);
    let frames = (5.0 * 30.0 + 40.0) as usize * sr as usize;
    let whole = dj_engine::render(&cfg, &media, t.clone(), Vec::new(), frames).unwrap();

    let mut loads: BTreeMap<String, usize> = BTreeMap::new();
    let mut out_l = Vec::with_capacity(frames);
    let mut load = |track| {
        let name = names.iter().find(|n| id(n) == track).unwrap().clone();
        *loads.entry(name).or_default() += 1;
        Ok(media.get(&track).map(|a| (*a).clone()).unwrap())
    };
    let mut sink = |l: &[f32], _r: &[f32]| {
        out_l.extend_from_slice(l);
        Ok(())
    };
    dj_engine::render_windowed(&cfg, &t, frames, &mut load, &mut sink).unwrap();
    assert_eq!(out_l.len(), frames);
    let diff = out_l
        .iter()
        .zip(&whole.left)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    println!("max difference windowed vs whole: {diff:e}; loads {loads:?}");
    assert_eq!(diff, 0.0);
    assert!(loads.values().all(|&n| n == 1), "{loads:?}");
    assert_eq!(loads.len(), 6);
}
