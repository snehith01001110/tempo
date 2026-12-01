//! Milestone M2 acceptance: the offline engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use common::*;
use dj_core::timeline::{AutomationLane, CurveShape, DeckLanes, LanePoint};
use dj_engine::{Swap, render};

#[test]
fn a_deck_follows_its_warp_map_within_1_ms() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let (track, clicks) = click_track(sr, 120.0, 30.0, 0.25);
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("clicks"), track);

    // Constant 3% speed-up, then a ramp from 0.97 to 1.04 with an anchor per beat.
    let constant = vec![
        anchor(0, 0.0),
        anchor(sr as u64 * 25, sr as f64 * 25.0 * 1.03),
    ];
    let mut ramp = vec![anchor(0, 0.0)];
    let (mut out, mut src) = (0u64, 0.0f64);
    for k in 0..48 {
        let ratio = 0.97 + 0.07 * f64::from(k) / 47.0;
        let beat_src = sr as f64 * 0.5;
        out += (beat_src / ratio).round() as u64;
        src += beat_src;
        ramp.push(anchor(out, src));
    }
    for (label, anchors) in [("constant 1.03", constant), ("ramp 0.97..1.04", ramp)] {
        let timeline = single_clip(sr, "clicks", anchors.clone(), DeckLanes::default());
        let frames = timeline.clips[0].warp.span().unwrap().1 as usize;
        let audio = render(&cfg, &media, timeline.clone(), Vec::new(), frames).unwrap();
        let found = click_times(&audio.left, sr);
        let warp = &timeline.clips[0].warp;
        let mut worst = 0.0f64;
        let mut checked = 0;
        for &c in &clicks {
            let Some(expected) = output_time_of(warp, c) else {
                continue;
            };
            // Skip the first 50 ms after the stretcher engages.
            if expected < 0.05 * f64::from(sr) || expected > frames as f64 - 0.01 * f64::from(sr) {
                continue;
            }
            let nearest = found
                .iter()
                .map(|&f| (f - expected).abs())
                .fold(f64::INFINITY, f64::min);
            worst = worst.max(nearest);
            checked += 1;
        }
        let worst_ms = worst / f64::from(sr) * 1e3;
        println!("{label}: {checked} clicks, worst deviation {worst_ms:.3} ms");
        assert!(checked > 20, "{label}: only {checked} clicks checked");
        assert!(worst_ms <= 1.0, "{label}: worst deviation {worst_ms:.3} ms");
    }
}

#[test]
fn two_synced_click_tracks_align_within_3_ms_over_32_beats() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let (a, a_clicks) = click_track(sr, 124.0, 40.0, 0.1);
    let (b, b_clicks) = click_track(sr, 120.0, 40.0, 0.3);
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("a"), a);
    media.insert(id("b"), b);
    // A plays natively; B's beat k lands on A's beat 16 + k, one anchor per beat.
    let a_beat = |k: usize| a_clicks[k];
    let b_anchors: Vec<_> = b_clicks[..=33]
        .iter()
        .enumerate()
        .map(|(k, &src)| anchor(a_beat(16 + k) as u64, src))
        .collect();
    let end = a_beat(16 + 33) as u64;
    let deck_a = clip(
        0,
        "a",
        vec![anchor(0, 0.0), anchor(end, end as f64)],
        DeckLanes::default(),
    );
    let deck_b = clip(1, "b", b_anchors, DeckLanes::default());
    let render_one = |clips| {
        let mut t = timeline(sr, clips);
        t.revision = 1;
        render(&cfg, &media, t, Vec::new(), end as usize).unwrap()
    };
    let out_a = render_one(vec![deck_a]);
    let out_b = render_one(vec![deck_b]);
    let (ta, tb) = (click_times(&out_a.left, sr), click_times(&out_b.left, sr));
    let mut worst = 0.0f64;
    for k in 1..=32 {
        let expected = a_beat(16 + k);
        let near = |found: &[f64]| {
            found
                .iter()
                .copied()
                .min_by(|x, y| (x - expected).abs().total_cmp(&(y - expected).abs()))
                .unwrap()
        };
        let d = (near(&ta) - near(&tb)).abs() / f64::from(sr) * 1e3;
        worst = worst.max(d);
    }
    println!("worst beat misalignment over 32 beats: {worst:.3} ms");
    assert!(worst <= 3.0, "{worst:.3} ms");
}

/// Native 2 s, 2% faster for 2 s, native again for 2 s.
fn speed_bump(sr: u32) -> Vec<dj_core::timeline::WarpAnchor> {
    let s = f64::from(sr);
    let u = u64::from(sr);
    vec![
        anchor(0, 0.0),
        anchor(2 * u, 2.0 * s),
        anchor(4 * u, 4.04 * s),
        anchor(6 * u, 6.04 * s),
    ]
}

#[test]
fn switching_between_bypass_and_stretch_is_seamless() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = f64::from(sr);
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("sine"), sine_track(sr, 440.0, 0.5, 12.0));
    let timeline = single_clip(sr, "sine", speed_bump(sr), DeckLanes::default());
    let frames = 6 * sr as usize;
    let audio = render(&cfg, &media, timeline, Vec::new(), frames).unwrap();
    // Measure inside the clip, away from its edge fades.
    let body = &audio.left[(0.05 * s) as usize..frames - (0.05 * s) as usize];
    let max_step = max_abs_step(body);
    let natural = 2.0 * std::f64::consts::PI * 440.0 / s * 0.5;
    println!("max sample step {max_step:.4} (sine's own {natural:.4})");
    assert!(
        f64::from(max_step) < natural * 1.5,
        "a click: step {max_step}"
    );
    let (lo, hi) = rms_range_db(body, (0.005 * s) as usize, 0.5 / std::f64::consts::SQRT_2);
    println!("short-term level range {lo:+.2} .. {hi:+.2} dB");
    assert!(
        lo > -1.5 && hi < 1.5,
        "level dips or bumps: {lo:.2} .. {hi:.2} dB"
    );
}

#[test]
fn a_deck_returns_to_bypass_only_while_silent() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = f64::from(sr);
    let u = u64::from(sr);
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("sine"), sine_track(sr, 440.0, 0.5, 12.0));
    // The fader dips to silence between 4.6 s and 4.8 s, after the speed bump.
    let fader = AutomationLane {
        points: vec![
            LanePoint {
                at: 0,
                value: 1.0,
                shape: CurveShape::Hold,
            },
            LanePoint {
                at: 45 * u / 10,
                value: 1.0,
                shape: CurveShape::Linear,
            },
            LanePoint {
                at: 46 * u / 10,
                value: 0.0,
                shape: CurveShape::Hold,
            },
            LanePoint {
                at: 48 * u / 10,
                value: 0.0,
                shape: CurveShape::Linear,
            },
            LanePoint {
                at: 49 * u / 10,
                value: 1.0,
                shape: CurveShape::Hold,
            },
        ],
    };
    let lanes = DeckLanes {
        gain: Some(fader),
        ..DeckLanes::default()
    };
    let frames = 6 * sr as usize;
    let bumped = render(
        &cfg,
        &media,
        single_clip(sr, "sine", speed_bump(sr), lanes),
        Vec::new(),
        frames,
    )
    .unwrap();
    // Reference: the same source positions, read without any stretching.
    let native = vec![anchor(0, 0.04 * s), anchor(6 * u, 6.04 * s)];
    let reference = render(
        &cfg,
        &media,
        single_clip(sr, "sine", native, DeckLanes::default()),
        Vec::new(),
        frames,
    )
    .unwrap();
    let window = (5.4 * s) as usize..(5.9 * s) as usize;
    let diff = bumped.left[window.clone()]
        .iter()
        .zip(&reference.left[window])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    println!("after the silent dip, max difference from pure bypass: {diff:.2e}");
    assert!(diff < 1e-4, "{diff}");
    // While audible after the bump, it stays on the stretcher (no dip, checked above), so the
    // signals differ before the dip.
    let before = (4.3 * s) as usize..(4.45 * s) as usize;
    let diff_before = bumped.left[before.clone()]
        .iter()
        .zip(&reference.left[before])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    println!("before the dip (stretched, phase drifted): {diff_before:.2e}");
    assert!(diff_before > 1e-2);
}

#[test]
fn a_stretch_needed_without_warning_starts_on_the_resampling_path() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = f64::from(sr);
    let u = u64::from(sr);
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("sine"), sine_track(sr, 440.0, 0.5, 12.0));
    let base = single_clip(
        sr,
        "sine",
        vec![anchor(0, 0.0), anchor(6 * u, 6.0 * s)],
        DeckLanes::default(),
    );
    // At 2 s a new timeline speeds the deck up by 2% at once: no look-ahead was possible.
    let mut sudden = single_clip(
        sr,
        "sine",
        vec![
            anchor(0, 0.0),
            anchor(2 * u, 2.0 * s),
            anchor(6 * u, 2.0 * s + 4.08 * s),
        ],
        DeckLanes::default(),
    );
    sudden.revision = 2;
    sudden.start_sample = 2 * u;
    let frames = 6 * sr as usize;
    let audio = render(&cfg, &media, base, vec![Swap { timeline: sudden }], frames).unwrap();
    let body = &audio.left[(1.5 * s) as usize..(3.0 * s) as usize];
    let natural = 2.0 * std::f64::consts::PI * 440.0 * 1.02 / s * 0.5;
    let step = max_abs_step(body);
    let (lo, hi) = rms_range_db(body, (0.005 * s) as usize, 0.5 / std::f64::consts::SQRT_2);
    println!("max step {step:.4} (sine's own {natural:.4}); level {lo:+.2} .. {hi:+.2} dB");
    assert!(f64::from(step) < natural * 1.5, "a click: step {step}");
    assert!(lo > -3.0 && hi < 3.0, "level {lo:.2} .. {hi:.2} dB");
}

#[test]
fn timeline_swaps_are_seamless() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("sine"), sine_track(sr, 330.0, 0.5, 6.0));
    let s = u64::from(sr);
    let anchors = vec![anchor(0, 0.0), anchor(4 * s, 4.0 * f64::from(sr) * 1.01)];
    let base = single_clip(sr, "sine", anchors.clone(), DeckLanes::default());
    let frames = 4 * sr as usize;
    let reference = render(&cfg, &media, base.clone(), Vec::new(), frames).unwrap();

    // 1. Swapping in an identical timeline (new revision) changes nothing, bit for bit.
    let mut same = base.clone();
    same.revision = 2;
    same.start_sample = 2 * s + 77;
    let swapped = render(
        &cfg,
        &media,
        base.clone(),
        vec![Swap { timeline: same }],
        frames,
    )
    .unwrap();
    assert_eq!(swapped.left, reference.left);

    // 2. Swapping to a timeline whose fader drops to 0.3 at the swap point: smoothed, no click.
    let mut lower = base.clone();
    lower.revision = 3;
    lower.start_sample = 2 * s;
    lower.clips[0].lanes.gain = Some(AutomationLane {
        points: vec![
            LanePoint {
                at: 0,
                value: 1.0,
                shape: CurveShape::Hold,
            },
            LanePoint {
                at: 2 * s,
                value: 0.3,
                shape: CurveShape::Hold,
            },
        ],
    });
    let audio = render(&cfg, &media, base, vec![Swap { timeline: lower }], frames).unwrap();
    let natural = 2.0 * std::f64::consts::PI * 330.0 / f64::from(sr) * 0.5;
    let around = &audio.left[(2 * s - 2_000) as usize..(2 * s + 2_000) as usize];
    let step = max_abs_step(around);
    println!("max step around the swap {step:.4} (sine's own {natural:.4})");
    assert!(f64::from(step) < natural * 1.2);
}

#[test]
fn a_source_jump_resyncs_the_stretcher_and_keeps_playing() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = f64::from(sr);
    let u = u64::from(sr);
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("sine"), sine_track(sr, 440.0, 0.5, 20.0));
    let base = single_clip(
        sr,
        "sine",
        vec![anchor(0, 0.0), anchor(6 * u, 6.0 * s * 1.02)],
        DeckLanes::default(),
    );
    // A buggy revision that moves the source position 1 s ahead at 3 s.
    let mut jumped = single_clip(
        sr,
        "sine",
        vec![anchor(0, s), anchor(6 * u, s + 6.0 * s * 1.02)],
        DeckLanes::default(),
    );
    jumped.revision = 2;
    jumped.start_sample = 3 * u;
    let mut engine = dj_engine::Engine::new(&cfg);
    engine.install(base, &media).unwrap();
    let n = engine.block_frames();
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut out = Vec::new();
    while engine.position() < 5 * u {
        if engine.position() >= 3 * u && engine.timeline().is_some_and(|t| t.revision == 1) {
            let _old = engine.install(jumped.clone(), &media).unwrap();
        }
        engine.render_block(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    assert_eq!(engine.stretcher_resyncs(), 1);
    let after = &out[(3.5 * s) as usize..(4.5 * s) as usize];
    let (lo, hi) = rms_range_db(after, (0.005 * s) as usize, 0.5 / std::f64::consts::SQRT_2);
    println!("after the jump: level {lo:+.2} .. {hi:+.2} dB");
    assert!(lo > -1.5 && hi < 1.5);
}

#[cfg(debug_assertions)]
#[test]
fn the_render_loop_does_not_allocate() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("a"), sine_track(sr, 220.0, 0.4, 20.0));
    media.insert(id("b"), sine_track(sr, 330.0, 0.4, 20.0));
    let t = timeline(sr, busy_clips(sr));
    let mut engine = dj_engine::Engine::new(&cfg);
    engine.install(t, &media).unwrap();
    let n = engine.block_frames();
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    for _ in 0..50 {
        engine.render_block(&mut l, &mut r);
    }
    let before = assert_no_alloc::violation_count();
    assert_no_alloc::assert_no_alloc(|| {
        for _ in 0..3_000 {
            engine.render_block(&mut l, &mut r);
        }
    });
    let violations = assert_no_alloc::violation_count() - before;
    assert_eq!(violations, 0, "allocations in the render loop");
}

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

#[test]
fn renders_at_least_20x_real_time() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("a"), sine_track(sr, 220.0, 0.4, 70.0));
    media.insert(id("b"), sine_track(sr, 330.0, 0.4, 70.0));
    let t = timeline(sr, busy_clips(sr));
    let seconds = 60.0;
    let frames = (seconds * f64::from(sr)) as usize;
    let start = std::time::Instant::now();
    let _ = render(&cfg, &media, t, Vec::new(), frames).unwrap();
    let factor = seconds / start.elapsed().as_secs_f64();
    println!("rendered {seconds} s at {factor:.1}x real time (two decks, both stretched, full FX)");
    if cfg!(debug_assertions) {
        println!("(debug build: the 20x bar is checked in release, see CI)");
    } else {
        assert!(factor >= 20.0, "{factor:.1}x");
    }
}
