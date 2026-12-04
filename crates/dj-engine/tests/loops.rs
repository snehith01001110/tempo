//! Loops and jumps inside a clip (EN-01, ADR 0025): continuous through the stretcher, the same
//! live and offline, allocation-free, fast enough.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use common::*;
use dj_core::timeline::DeckLanes;
use dj_engine::{AudioOutput, MockOutput, live, prepare, render};

fn setup() -> (
    dj_core::config::EngineConfig,
    dj_engine::MediaLibrary,
    dj_core::timeline::Timeline,
) {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("a"), sine_track(sr, 220.0, 0.4, 30.0));
    media.insert(id("b"), sine_track(sr, 330.0, 0.4, 30.0));
    let t = timeline(sr, busy_looping_clips(sr));
    (cfg, media, t)
}

#[test]
fn a_loop_never_clicks_and_never_restarts_the_stretcher() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = u64::from(sr);
    // 441.3 Hz does not fit a whole number of cycles into the loop: every wrap jumps phase.
    let (hz, amp) = (441.3, 0.5);
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("sine"), sine_track(sr, hz, amp, 20.0));
    let natural = (2.0 * std::f64::consts::PI * hz / f64::from(sr) * amp) as f32;
    // What a jump without a crossfade would do: from the sine at 1.25 s straight to 1 s.
    let at = |t: f64| amp * (2.0 * std::f64::consts::PI * hz * t).sin();
    let hard = (at(1.25) - at(1.0)).abs() as f32;
    assert!(hard > 20.0 * natural, "{hard}");
    for ratio in [1.0, 1.03] {
        let anchors = looping_anchors(ratio, s, s / 4, 40, 14 * s);
        let jumps = anchors.iter().filter(|a| a.is_jump()).count();
        let t = single_clip(sr, "sine", anchors, DeckLanes::default());
        let mut engine = dj_engine::Engine::new(&cfg);
        engine.install(t, &media).unwrap();
        let n = engine.block_frames();
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        let mut out = Vec::new();
        while engine.position() < 13 * s {
            engine.render_block(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        let step = max_abs_step(&out[(s / 2) as usize..]);
        println!(
            "ratio {ratio}: {jumps} jumps, largest step {step:.4} (a sine's own {natural:.4}), \
             {} stretcher resyncs",
            engine.stretcher_resyncs()
        );
        assert_eq!(jumps, 39);
        assert_eq!(engine.stretcher_resyncs(), 0);
        assert!(step < natural * 1.5, "ratio {ratio}: {step}");
    }
}

#[test]
fn a_looping_timeline_renders_the_same_twice_and_live() {
    let (cfg, media, t) = setup();
    let frames = 6 * cfg.sample_rate_hz as usize;
    let once = render(&cfg, &media, t.clone(), Vec::new(), frames).unwrap();
    let twice = render(&cfg, &media, t.clone(), Vec::new(), frames).unwrap();
    assert!(once == twice, "two offline renders differ");

    let (mut ctl, mut renderer, source) = live(&cfg);
    ctl.send(prepare(&cfg, t, &media).unwrap()).unwrap();
    let mut device = MockOutput::new(cfg.sample_rate_hz, 512);
    device.start(Box::new(source)).unwrap();
    let mut out = Vec::new();
    renderer.pump();
    while out.len() / 2 < frames + 4_096 {
        out.extend_from_slice(device.callback());
        renderer.pump();
    }
    assert_eq!(ctl.status().xruns, 0);
    let latency = dj_engine::Engine::new(&cfg).latency();
    let fade = (cfg.output.underrun_fade_ms / 1e3 * f64::from(cfg.sample_rate_hz)) as usize + 1;
    let live_left: Vec<f32> = out.iter().step_by(2).copied().collect();
    let live_right: Vec<f32> = out.iter().skip(1).step_by(2).copied().collect();
    let mut worst = 0.0f32;
    for i in fade..frames {
        worst = worst
            .max((live_left[latency + i] - once.left[i]).abs())
            .max((live_right[latency + i] - once.right[i]).abs());
    }
    println!("looping timeline, live vs offline: max difference {worst:e}");
    assert_eq!(worst, 0.0);
}

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

#[cfg(debug_assertions)]
#[test]
fn rendering_loops_does_not_allocate() {
    let (cfg, media, t) = setup();
    let mut engine = dj_engine::Engine::new(&cfg);
    engine.install(t, &media).unwrap();
    let n = engine.block_frames();
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    for _ in 0..50 {
        engine.render_block(&mut l, &mut r);
    }
    let before = assert_no_alloc::violation_count();
    assert_no_alloc::assert_no_alloc(|| {
        // 20 s: hundreds of jumps on both decks.
        for _ in 0..(20 * cfg.sample_rate_hz as usize / n) {
            engine.render_block(&mut l, &mut r);
        }
    });
    assert_eq!(assert_no_alloc::violation_count() - before, 0);
    assert_eq!(engine.stretcher_resyncs(), 0);
}

#[test]
fn renders_loops_at_least_20x_real_time() {
    let (cfg, media, t) = setup();
    let seconds = 60.0;
    let frames = (seconds * f64::from(cfg.sample_rate_hz)) as usize;
    let start = std::time::Instant::now();
    let _ = render(&cfg, &media, t, Vec::new(), frames).unwrap();
    let factor = seconds / start.elapsed().as_secs_f64();
    println!(
        "rendered {seconds} s at {factor:.1}x real time (two decks stretched, looping, full FX)"
    );
    if cfg!(debug_assertions) {
        println!("(debug build: the 20x bar is checked in release, see CI)");
    } else {
        assert!(factor >= 20.0, "{factor:.1}x");
    }
}
