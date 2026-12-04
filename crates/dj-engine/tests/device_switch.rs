//! The output device changes mid-set (ADR 0044): the mock device stands for the system's output
//! switching to a Bluetooth speaker at 44.1 kHz, back to 48 kHz, to a hands-free mono device and
//! to a six-channel interface, and for a device that cannot be opened at all.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use common::*;
use dj_core::timeline::DeckLanes;
use dj_engine::{
    AudioOutput, Controller, DeviceFormats, MockOutput, Renderer, SupportedFormat, live, prepare,
};

const BUFFER: u32 = 512;
const TONE_HZ: f64 = 330.0;

fn device(rates: &[u32], channels: u16) -> DeviceFormats {
    DeviceFormats {
        current: Some((rates[0], channels)),
        supported: rates
            .iter()
            .map(|&r| SupportedFormat::at(r, channels))
            .collect(),
    }
}

/// A set playing one steady sine, on a 48 kHz stereo mock device.
fn setup() -> (Controller, Renderer, MockOutput, u32) {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let (s, f) = (u64::from(sr), f64::from(sr));
    let mut media = dj_engine::MediaLibrary::new();
    media.insert(id("a"), sine_track(sr, TONE_HZ, 0.4, 40.0));
    let t = single_clip(
        sr,
        "a",
        vec![anchor(0, 0.0), anchor(40 * s, 40.0 * f)],
        DeckLanes::default(),
    );
    let (mut ctl, mut renderer, source) = live(&cfg);
    ctl.send(prepare(&cfg, t, &media).unwrap()).unwrap();
    let mut out = MockOutput::with_device(sr, device(&[sr], 2), BUFFER)
        .with_fade_ms(cfg.output.underrun_fade_ms);
    let info = out.start(Box::new(source)).unwrap();
    assert_eq!(
        (info.sample_rate_hz, info.channels, info.resampled),
        (sr, 2, false)
    );
    renderer.pump();
    (ctl, renderer, out, sr)
}

/// Runs `seconds` of device callbacks at the open format, calling `maintain` after each like
/// the control loop; returns the first channel.
fn run(out: &mut MockOutput, renderer: &mut Renderer, seconds: f64) -> Vec<f32> {
    let format = out.format().unwrap();
    let ch = usize::from(format.channels);
    let callbacks = (seconds * f64::from(format.sample_rate_hz) / f64::from(BUFFER)) as usize;
    let mut first = Vec::new();
    for _ in 0..callbacks {
        first.extend(out.callback().iter().step_by(ch).copied());
        renderer.pump();
        assert!(out.maintain().unwrap().is_none());
    }
    first
}

/// Switches the device and drives callbacks until the reopen; returns what was played meanwhile
/// (first channel) and the callbacks it took.
fn switch(
    out: &mut MockOutput,
    renderer: &mut Renderer,
    to: DeviceFormats,
) -> (Vec<f32>, usize, dj_engine::OutputInfo) {
    out.switch_device(to);
    let mut played = Vec::new();
    for n in 1..=10 {
        let ch = usize::from(out.format().map_or(2, |f| f.channels));
        played.extend(out.callback().iter().step_by(ch).copied());
        renderer.pump();
        if let Some(info) = out.maintain().unwrap() {
            return (played, n, info);
        }
    }
    panic!("the device was not reopened");
}

/// The largest step a sine of this peak can take at `rate_hz`.
fn natural_step(peak: f32, rate_hz: u32) -> f32 {
    std::f32::consts::TAU * TONE_HZ as f32 / rate_hz as f32 * peak
}

#[test]
fn a_device_switch_mid_set_reopens_at_the_new_format_and_the_clock_runs_on() {
    let (ctl, mut renderer, mut out, sr) = setup();
    let first = run(&mut out, &mut renderer, 1.0);
    let peak = first[sr as usize / 2..]
        .iter()
        .fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.1, "{peak}");
    let steps = [
        (
            "Bluetooth A2DP, 44.1 kHz",
            device(&[44_100], 2),
            44_100,
            2,
            true,
        ),
        (
            "back to 48 kHz",
            device(&[44_100, 48_000], 2),
            48_000,
            2,
            false,
        ),
        (
            "hands-free, mono",
            device(&[24_000, 16_000], 1),
            24_000,
            1,
            true,
        ),
        (
            "six channels, 96 kHz",
            device(&[96_000], 6),
            96_000,
            6,
            true,
        ),
        ("88.2 kHz stereo", device(&[88_200], 2), 88_200, 2, true),
    ];
    let mut last_rate = sr;
    let mut tail = first;
    for (i, (name, to, rate, channels, resampled)) in steps.into_iter().enumerate() {
        let played_before = ctl.status().played;
        let (during, callbacks, info) = switch(&mut out, &mut renderer, to);
        assert_eq!(
            (info.sample_rate_hz, info.channels, info.resampled),
            (rate, channels, resampled),
            "{name}"
        );
        let after = run(&mut out, &mut renderer, 1.0);
        let played = ctl.status().played - played_before;
        // The clock: a second at the new rate takes a second of engine frames.
        let device_s =
            after.len() as f64 / f64::from(rate) + during.len() as f64 / f64::from(last_rate);
        let engine_s = played as f64 / f64::from(sr);
        // The gap: from the last loud sample on the old device to the first on the new.
        let loud = 0.5 * peak;
        let old = [&tail[..], &during[..]].concat();
        let old_end = old.iter().rposition(|v| v.abs() >= loud).unwrap();
        let old_len = old.len();
        let new_start = after.iter().position(|v| v.abs() >= loud).unwrap();
        let gap_ms = (old_len - old_end) as f64 / f64::from(last_rate) * 1e3
            + new_start as f64 / f64::from(rate) * 1e3;
        // Click-free: no step larger than the sine's own on either side of the switch.
        let old_step = max_abs_step(&old[tail.len() / 2..]);
        let new_step = max_abs_step(&after);
        let bound_old = natural_step(peak, last_rate) * 1.1;
        let bound_new = natural_step(peak, rate) * 1.1;
        println!(
            "{name}: reopened at {} Hz × {} after {callbacks} callbacks; gap {gap_ms:.1} ms; \
             {device_s:.3} s of device time took {engine_s:.3} s of engine frames; \
             largest step {old_step:.4} before (bound {bound_old:.4}), {new_step:.4} after \
             (bound {bound_new:.4})",
            info.sample_rate_hz, info.channels
        );
        assert!(callbacks <= 2, "{name}: {callbacks}");
        assert!(gap_ms < 60.0, "{name}: {gap_ms} ms");
        assert!(
            (device_s - engine_s).abs() < 0.06,
            "{name}: {device_s} vs {engine_s}"
        );
        assert!(old_step <= bound_old, "{name}: {old_step}");
        assert!(new_step <= bound_new, "{name}: {new_step}");
        assert_eq!(out.status().reopens as usize, i + 1);
        last_rate = rate;
        tail = after;
    }
    assert_eq!(ctl.status().xruns, 0);
}

#[test]
fn a_device_that_cannot_open_is_retried_with_backoff_and_reported() {
    let (ctl, mut renderer, mut out, sr) = setup();
    run(&mut out, &mut renderer, 0.5);
    // The system switches to a device that offers nothing the engine can open.
    out.switch_device(DeviceFormats::default());
    out.callback();
    let err = out.maintain().unwrap_err().to_string();
    let st = out.status();
    println!("while closed: {err}; status error {:?}", st.error);
    assert!(st.device_lost && st.open.is_none());
    assert_eq!(st.error.as_deref(), Some(err.as_str()));
    // Paced: no second attempt at once, and the clock stops (nothing is taken from the ring).
    let played = ctl.status().played;
    for _ in 0..20 {
        assert!(out.callback().iter().all(|&v| v == 0.0));
        renderer.pump();
        assert!(out.maintain().unwrap().is_none());
    }
    assert_eq!(ctl.status().played, played);
    // A usable device appears: nothing reports it while no stream is open, so the output finds
    // it at its next look (every 250 ms), well before the paced retry (500 ms); the error
    // clears, the clock runs.
    let appeared = out.elapsed();
    out.switch_device(device(&[44_100], 2));
    let info = loop {
        if let Some(info) = out.maintain().unwrap() {
            break info;
        }
        out.callback();
        renderer.pump();
    };
    let waited = out.elapsed() - appeared;
    println!(
        "a device appeared: reopened after {:.0} ms",
        waited.as_secs_f64() * 1e3
    );
    assert!(waited.as_secs_f64() <= 0.25 + 0.011, "{waited:?}");
    assert_eq!(info.sample_rate_hz, 44_100);
    assert_eq!(out.status().error, None);
    run(&mut out, &mut renderer, 0.5);
    let ran = (ctl.status().played - played) as f64 / f64::from(sr);
    println!("after the reopen, 0.5 s of device time took {ran:.3} s of engine frames");
    assert!((ran - 0.5).abs() < 0.05, "{ran}");
}

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

#[cfg(debug_assertions)]
#[test]
fn converting_callbacks_do_not_allocate() {
    let (_ctl, mut renderer, mut out, _) = setup();
    for (to, channels) in [
        (device(&[44_100], 2), 2),
        (device(&[16_000], 1), 1),
        (device(&[96_000], 6), 6),
    ] {
        let (_, _, info) = switch(&mut out, &mut renderer, to);
        assert_eq!(info.channels, channels);
        let before = assert_no_alloc::violation_count();
        assert_no_alloc::assert_no_alloc(|| {
            for _ in 0..300 {
                out.callback();
                renderer.pump();
            }
        });
        assert_eq!(assert_no_alloc::violation_count() - before, 0);
    }
}
