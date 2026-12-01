//! Live playback through the ring, driven by a mock device clock.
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
    media.insert(id("a"), sine_track(sr, 220.0, 0.4, 20.0));
    media.insert(id("b"), sine_track(sr, 330.0, 0.4, 20.0));
    let t = timeline(sr, busy_clips(sr));
    (cfg, media, t)
}

#[test]
fn live_output_equals_the_offline_render() {
    let (cfg, media, t) = setup();
    let (mut ctl, mut renderer, source) = live(&cfg);
    ctl.send(prepare(&cfg, t.clone(), &media).unwrap()).unwrap();
    let mut device = MockOutput::new(cfg.sample_rate_hz, 512);
    device.start(Box::new(source)).unwrap();
    let frames = 4 * cfg.sample_rate_hz as usize;
    let mut out = Vec::new();
    renderer.pump();
    while out.len() / 2 < frames + 4_096 {
        out.extend_from_slice(device.callback());
        renderer.pump();
    }
    let st = ctl.status();
    assert_eq!(st.xruns, 0);
    println!(
        "metrics: render p99 {} µs (max {} µs, budget {} µs), ring low {} of {} frames, limiter {:.2} dB",
        st.render_p99_us,
        st.render_max_us,
        st.block_budget_us,
        st.ring_low_frames,
        st.ring_capacity_frames,
        st.limiter_reduction_db
    );
    assert!(
        st.render_p99_us > 0 && st.render_p99_us <= st.render_max_us.next_power_of_two().max(4) * 2
    );
    assert!(st.ring_low_frames > 0 && st.ring_low_frames <= st.ring_capacity_frames);
    let offline = render(&cfg, &media, t, Vec::new(), frames).unwrap();
    let latency = dj_engine::Engine::new(&cfg).latency();
    let fade = (cfg.output.underrun_fade_ms / 1e3 * f64::from(cfg.sample_rate_hz)) as usize + 1;
    let live_left: Vec<f32> = out.iter().step_by(2).copied().collect();
    let mut worst = 0.0f32;
    for i in fade..frames {
        worst = worst.max((live_left[latency + i] - offline.left[i]).abs());
    }
    println!("live vs offline: max difference {worst:e}");
    assert_eq!(worst, 0.0);
}

#[test]
fn underruns_fade_out_count_and_recover_without_a_click() {
    let (cfg, media, t) = setup();
    let (mut ctl, mut renderer, source) = live(&cfg);
    ctl.send(prepare(&cfg, t, &media).unwrap()).unwrap();
    let mut device = MockOutput::new(cfg.sample_rate_hz, 512);
    device.start(Box::new(source)).unwrap();
    let mut out = Vec::new();
    renderer.pump();
    for _ in 0..40 {
        out.extend_from_slice(device.callback());
        renderer.pump();
    }
    // The renderer stalls for 60 callbacks (640 ms; the ring holds 200 ms).
    for _ in 0..60 {
        out.extend_from_slice(device.callback());
    }
    let xruns = ctl.status().xruns;
    for _ in 0..40 {
        renderer.pump();
        out.extend_from_slice(device.callback());
    }
    println!("xruns counted: {xruns}");
    assert!(xruns >= 35, "{xruns}");
    assert_eq!(ctl.status().xruns, xruns, "recovered");
    // No sample step larger than the signal's own (two summed sines) anywhere.
    let left: Vec<f32> = out.iter().step_by(2).copied().collect();
    let skip = 2 * 512;
    let step = max_abs_step(&left[skip..]);
    let natural = 2.0 * std::f32::consts::PI * 330.0 / cfg.sample_rate_hz as f32 * 0.8;
    println!("max step {step:.4} (natural bound {natural:.4})");
    assert!(step < natural * 1.5, "{step}");
}

#[test]
fn timelines_swap_at_their_start_and_are_retired_to_the_janitor() {
    let (cfg, media, t) = setup();
    let sr = cfg.sample_rate_hz;
    let (mut ctl, mut renderer, source) = live(&cfg);
    ctl.send(prepare(&cfg, t.clone(), &media).unwrap()).unwrap();
    let mut device = MockOutput::new(sr, 512);
    device.start(Box::new(source)).unwrap();
    let mut second = t.clone();
    second.revision = 2;
    second.start_sample = u64::from(sr); // one second in
    second.clips[1].lanes = DeckLanes::default();
    let mut sent = false;
    let mut swapped_at = None;
    for _ in 0..400 {
        renderer.pump();
        device.callback();
        if !sent && ctl.status().rendered > u64::from(sr) / 2 {
            ctl.send(prepare(&cfg, second.clone(), &media).unwrap())
                .unwrap();
            sent = true;
        }
        if swapped_at.is_none() && ctl.status().revision == 2 {
            swapped_at = Some(ctl.status().revision_start);
        }
        ctl.collect();
    }
    let at = swapped_at.expect("never swapped");
    let block = u64::from(cfg.block_frames);
    println!("swapped by sample {at} (start {})", u64::from(sr));
    assert!(at >= u64::from(sr) && at <= u64::from(sr) + block, "{at}");
}

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

#[cfg(debug_assertions)]
#[test]
fn rendering_callbacks_and_swaps_do_not_allocate() {
    let (cfg, media, t) = setup();
    let (mut ctl, mut renderer, source) = live(&cfg);
    ctl.send(prepare(&cfg, t.clone(), &media).unwrap()).unwrap();
    let mut device = MockOutput::new(cfg.sample_rate_hz, 512);
    device.start(Box::new(source)).unwrap();
    for _ in 0..20 {
        renderer.pump();
        device.callback();
    }
    let mut next = t;
    next.revision = 2;
    next.start_sample = ctl.status().rendered + 10_000;
    ctl.send(prepare(&cfg, next, &media).unwrap()).unwrap();
    let before = assert_no_alloc::violation_count();
    assert_no_alloc::assert_no_alloc(|| {
        for _ in 0..500 {
            renderer.pump();
            device.callback();
        }
    });
    assert_eq!(assert_no_alloc::violation_count() - before, 0);
    assert_eq!(ctl.status().revision, 2);
    assert!(ctl.collect() >= 1);
}
