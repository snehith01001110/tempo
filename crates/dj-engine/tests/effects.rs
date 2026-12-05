//! Effects (EN-03, ADR 0025): reverb bus, echo hold, varispeed brake and spin-back, riser.
//! Each on a synthetic signal that shows what it does; then every effect at once: the same
//! offline and live, allocation-free, fast enough.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use common::*;
use dj_core::config::EngineConfig;
use dj_core::timeline::{AutomationLane, Clip, CurveShape, DeckLanes, LanePoint, Timeline};
use dj_engine::{
    AudioOutput, Engine, MediaLibrary, MockOutput, RenderRange, TrackBuffer, live, prepare, render,
    render_range,
};

fn lane(points: &[(u64, f32, CurveShape)]) -> Option<AutomationLane> {
    Some(AutomationLane {
        points: points
            .iter()
            .map(|&(at, value, shape)| LanePoint { at, value, shape })
            .collect(),
    })
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-30).log10()
}

/// With `DJ_EFFECTS_WAV_DIR` set, writes `x` there as `<name>.wav` for listening.
fn listen(name: &str, x: &[f32], sr: u32) {
    if let Some(dir) = std::env::var_os("DJ_EFFECTS_WAV_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dj_engine::Rendered {
            sample_rate_hz: sr,
            left: x.to_vec(),
            right: x.to_vec(),
        };
        dj_engine::write_wav(&dir.join(format!("{name}.wav")), &audio).unwrap();
    }
}

/// Renders `frames` without the limiter (the bare mix bus), left channel.
fn render_bare(cfg: &EngineConfig, media: &MediaLibrary, t: Timeline, frames: usize) -> Vec<f32> {
    let mut engine = Engine::new(cfg);
    engine.set_limiter(false);
    engine.install(t, media).unwrap();
    let n = engine.block_frames();
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut out = Vec::with_capacity(frames + n);
    while out.len() < frames {
        engine.render_block(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out.truncate(frames);
    out
}

/// Crossings of zero upwards, as sample positions (linearly interpolated).
fn upward_crossings(x: &[f32]) -> Vec<f64> {
    x.windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + f64::from(w[0] / (w[0] - w[1])))
        .collect()
}

#[test]
fn a_reverb_send_leaves_a_tail_of_the_set_decay() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = u64::from(sr);
    let mut media = MediaLibrary::new();
    // A dense cluster of 48 tones between 350 and 700 Hz: broadband enough that the tail does
    // not beat, and where the reverb's damping costs almost nothing.
    let n = (10 * s) as usize;
    let cluster: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / f64::from(sr);
            (0..48)
                .map(|k| {
                    let hz = 350.0 * 2f64.powf(f64::from(k) / 48.0 + 0.003 * f64::from(k * k % 7));
                    (2.0 * std::f64::consts::PI * hz * t + f64::from(k * k)).sin()
                })
                .sum::<f64>() as f32
                * 0.03
        })
        .collect();
    media.insert(
        id("tone"),
        TrackBuffer {
            left: cluster.clone(),
            right: cluster,
        },
    );
    // A second of tone sent to the reverb, its fader cut at 1 s; the deck owns on to 6 s.
    let lanes = DeckLanes {
        gain: lane(&[
            (s - 240, 1.0, CurveShape::Linear),
            (s, 0.0, CurveShape::Hold),
        ]),
        reverb_send: lane(&[(0, 1.0, CurveShape::Hold)]),
        ..DeckLanes::default()
    };
    let t = single_clip(
        sr,
        "tone",
        vec![anchor(0, 0.0), anchor(6 * s, 6.0 * f64::from(sr))],
        lanes,
    );
    let out = render_bare(&cfg, &media, t, (6 * s) as usize);
    listen("reverb-wash", &out, sr);
    let dry = render_bare(
        &cfg,
        &media,
        single_clip(
            sr,
            "tone",
            vec![anchor(0, 0.0), anchor(6 * s, 6.0 * f64::from(sr))],
            DeckLanes {
                gain: lane(&[
                    (s - 240, 1.0, CurveShape::Linear),
                    (s, 0.0, CurveShape::Hold),
                ]),
                ..DeckLanes::default()
            },
        ),
        (6 * s) as usize,
    );
    // Without the send nothing follows the cut.
    assert!(peak(&dry[(s + 2_400) as usize..]) < 1e-6);
    // With it: the tail's level every 100 ms from 1.1 s, fitted to a line in dB.
    let w = (s / 10) as usize;
    let levels: Vec<(f64, f64)> = (11..40)
        .map(|k| {
            let from = k * w;
            ((from as f64) / f64::from(sr), db(rms(&out[from..from + w])))
        })
        .collect();
    let n = levels.len() as f64;
    let (sx, sy) = levels
        .iter()
        .fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    let (sxx, sxy) = levels
        .iter()
        .fold((0.0, 0.0), |a, p| (a.0 + p.0 * p.0, a.1 + p.0 * p.1));
    let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
    let rt60 = -60.0 / slope;
    let first = levels[0].1 - db(rms(&out[s as usize / 2..s as usize]));
    println!(
        "reverb tail of a tone cluster: {first:+.1} dB of the dry at 1.1 s, decay {rt60:.3} s \
         (set {} s)",
        cfg.reverb.decay_s
    );
    assert!((rt60 / cfg.reverb.decay_s - 1.0).abs() < 0.10, "{rt60}");
    // No growth: no window more than 3 dB over the fitted decay.
    let intercept = (sy - slope * sx) / n;
    let over = levels
        .iter()
        .map(|p| p.1 - (intercept + slope * p.0))
        .fold(f64::NEG_INFINITY, f64::max);
    println!("  worst window {over:+.2} dB over the fitted decay");
    assert!(over < 3.0, "{levels:?}");
}

#[test]
fn a_held_echo_repeats_a_bar_and_its_return_cuts_it() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = u64::from(sr);
    let f = f64::from(sr);
    let bar = s; // a bar of 240 BPM, for a short test
    let mut media = MediaLibrary::new();
    let (track, _) = click_track(sr, 480.0, 12.0, 0.0);
    media.insert(id("clicks"), track);
    let held = bar; // the hold engages at the end of the first bar
    let cut = held + 8 * bar + bar / 2;
    let lanes = DeckLanes {
        gain: lane(&[
            (held - 240, 1.0, CurveShape::Linear),
            (held, 0.0, CurveShape::Hold),
        ]),
        echo_send: lane(&[(0, 1.0, CurveShape::Hold)]),
        echo_feedback: lane(&[(0, 0.5, CurveShape::Hold)]),
        echo_delay_samples: lane(&[(0, bar as f32 + 0.37, CurveShape::Hold)]),
        echo_hold: lane(&[
            (held - 240, 0.0, CurveShape::Linear),
            (held, 1.0, CurveShape::Hold),
        ]),
        echo_return: lane(&[
            (cut, 1.0, CurveShape::Hold),
            (cut + 1, 0.0, CurveShape::Hold),
        ]),
        ..DeckLanes::default()
    };
    let t = single_clip(
        sr,
        "clicks",
        vec![anchor(0, 0.0), anchor(12 * s, 12.0 * f)],
        lanes,
    );
    let out = render_bare(&cfg, &media, t, (12 * s) as usize);
    listen("echo-hold", &out, sr);
    let pass = |k: u64| &out[(held + k * bar + 480) as usize..(held + (k + 1) * bar) as usize];
    let (first_rms, first_peak) = (rms(pass(0)), peak(pass(0)));
    let mut worst = 0.0f64;
    for k in 1..8 {
        let d = db(rms(pass(k)) / first_rms);
        worst = worst.max(d.abs());
        assert!(d.abs() < 1.0, "pass {}: {d:+.2} dB", k + 1);
        assert!(peak(pass(k)) <= first_peak * 1.0001, "pass {} grows", k + 1);
    }
    let after = peak(&out[(cut + (0.01 * f) as u64) as usize..]);
    println!(
        "held echo: 8 passes within {worst:.3} dB of the first; 10 ms after the return is cut: \
         peak {after:e}"
    );
    assert!(after < 1e-4, "{after}");
}

/// A sine clip at `ratio` with a varispeed tail from `start`.
fn sine_tail(
    sr: u32,
    ratio: f64,
    start: u64,
    end: u64,
    varispeed: Vec<(u64, f32, CurveShape)>,
) -> Timeline {
    let lanes = DeckLanes {
        varispeed: lane(&varispeed),
        ..DeckLanes::default()
    };
    single_clip(
        sr,
        "src",
        vec![
            anchor(0, 0.0),
            anchor(start, start as f64 * ratio),
            anchor(end, end as f64 * ratio),
        ],
        lanes,
    )
}

#[test]
fn a_brake_falls_monotonically_into_silence() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = u64::from(sr);
    let mut media = MediaLibrary::new();
    media.insert(id("src"), sine_track(sr, 880.0, 0.4, 10.0));
    // A brake over one beat at 120 BPM, natively and from a stretched clip (the stretcher
    // fades out under the direct read). The brake starts at the pitch being heard: the ratio
    // when the deck plays the source directly, 1 when it is stretching (which keeps pitch).
    let beat = s / 2;
    for ratio in [1.0, 1.03] {
        let (start, end) = (2 * s, 2 * s + beat + s / 4);
        let t = sine_tail(
            sr,
            ratio,
            start,
            end,
            vec![
                (start, 1.0, CurveShape::Linear),
                (start + beat, 0.0, CurveShape::Hold),
            ],
        );
        let out = render_bare(&cfg, &media, t, (3 * s) as usize);
        listen(&format!("brake-ratio-{ratio}"), &out, sr);
        // Frequency from the time between upward crossings, from the brake on.
        let crossings = upward_crossings(&out[start as usize..(start + beat) as usize]);
        let periods: Vec<f64> = crossings.windows(2).map(|w| w[1] - w[0]).collect();
        let mut rises = 0;
        for (k, p) in periods.windows(2).enumerate() {
            if p[1] < p[0] - 0.5 {
                rises += 1;
                println!(
                    "  rise at {:.1} ms: {:.2} -> {:.2}",
                    crossings[k + 1] / f64::from(sr) * 1e3,
                    p[0],
                    p[1]
                );
            }
        }
        let first_hz = f64::from(sr) / periods[0];
        let last_hz = f64::from(sr) / periods[periods.len() - 1];
        let tail = rms(&out[(start + beat - s / 50) as usize..(start + beat) as usize]);
        let after = peak(&out[(start + beat + s / 100) as usize..]);
        let step = max_abs_step(&out[(start - s / 10) as usize..(start + s / 10) as usize]);
        let natural = (2.0 * std::f64::consts::PI * 880.0 * ratio / f64::from(sr) * 0.4) as f32;
        println!(
            "brake from ratio {ratio}: {first_hz:.0} Hz falling to {last_hz:.0} Hz over {} \
             periods, {rises} rises; last 20 ms at {:.1} dB, peak after {after:e}; largest step \
             around the start {:.2} of the sine's own",
            periods.len(),
            db(tail / 0.4),
            step / natural
        );
        assert_eq!(rises, 0, "pitch rises during the brake");
        assert!(first_hz > 800.0 && last_hz < 150.0, "{first_hz} {last_hz}");
        assert!(db(tail / 0.4) < -20.0);
        // From 10 ms after the platter stops: silent but for the isolator's ringing.
        assert!(after < 1e-4, "{after}");
        assert!(step < natural * 1.5, "{step} {natural}");
    }
}

#[test]
fn a_spin_back_reads_the_source_backwards() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = u64::from(sr);
    // A slow ramp: the output's level says where in the source the deck reads.
    let n = (10 * s) as usize;
    let ramp: Vec<f32> = (0..n).map(|k| 0.8 * k as f32 / n as f32).collect();
    let mut media = MediaLibrary::new();
    media.insert(
        id("src"),
        TrackBuffer {
            left: ramp.clone(),
            right: ramp,
        },
    );
    for rate in [-1.0f32, -3.0] {
        let (start, end) = (4 * s, 5 * s);
        let t = sine_tail(
            sr,
            1.0,
            start,
            end,
            vec![
                (start, 1.0, CurveShape::Linear),
                (start + s / 20, rate, CurveShape::Hold),
            ],
        );
        let out = render_bare(&cfg, &media, t, (5 * s) as usize);
        listen(&format!("spin-back-{rate}"), &out, sr);
        let slope = |from: u64, to: u64| {
            (f64::from(out[to as usize]) - f64::from(out[from as usize])) / (to - from) as f64
                * n as f64
                / 0.8
        };
        let before = slope(3 * s, start);
        let back = slope(start + s / 10, start + s / 2);
        println!("spin-back at {rate}: reads at {before:+.3} before, {back:+.3} during");
        assert!((before - 1.0).abs() < 0.01, "{before}");
        assert!(
            (back - f64::from(rate)).abs() < 0.02 * f64::from(rate).abs(),
            "{back}"
        );
    }
}

#[test]
fn a_deck_starting_inside_a_tail_reads_where_one_playing_through_would() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = u64::from(sr);
    let n = (10 * s) as usize;
    let ramp: Vec<f32> = (0..n).map(|k| 0.8 * k as f32 / n as f32).collect();
    let mut media = MediaLibrary::new();
    media.insert(
        id("src"),
        TrackBuffer {
            left: ramp.clone(),
            right: ramp,
        },
    );
    let (start, end) = (2 * s, 5 * s);
    let t = sine_tail(
        sr,
        1.0,
        start,
        end,
        vec![
            (start, 1.0, CurveShape::EqualPower),
            (start + s, -2.0, CurveShape::Linear),
            (start + 2 * s, -0.5, CurveShape::Hold),
        ],
    );
    let whole = render_bare(&cfg, &media, t.clone(), (5 * s) as usize);
    let from = start + s + s / 3 + 77;
    let mut part = Vec::new();
    render_range(
        &cfg,
        &t,
        &RenderRange {
            from,
            frames: s as usize,
            limiter: false,
            clips: None,
            riser: true,
        },
        &mut |_| Ok(media.get(&id("src")).unwrap()),
        &mut |l, _| {
            part.extend_from_slice(l);
            Ok(())
        },
    )
    .unwrap();
    // After the filters settle (50 ms), the same position: the same ramp value.
    let settle = (s / 20) as usize;
    let worst = (settle..part.len())
        .map(|i| (part[i] - whole[from as usize + i]).abs())
        .fold(0.0f32, f32::max);
    println!("started inside a varispeed tail: worst difference {worst:e}");
    assert!(worst < 1e-4, "{worst}");
}

#[test]
fn the_riser_sounds_at_its_level_the_same_every_time() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = u64::from(sr);
    let media = MediaLibrary::new();
    let mut t = timeline(sr, Vec::new());
    t.master.riser_level = lane(&[(0, 0.05, CurveShape::Hold)]);
    t.master.riser_hz = lane(&[(0, 1_000.0, CurveShape::Hold)]);
    let once = render_bare(&cfg, &media, t.clone(), (2 * s) as usize);
    listen("riser", &once, sr);
    let twice = render_bare(&cfg, &media, t.clone(), (2 * s) as usize);
    assert!(once == twice);
    let level = db(rms(&once[(s / 2) as usize..]) / 0.05);
    println!("riser at 0.05 RMS, 1 kHz: {level:+.2} dB of the level");
    assert!(level.abs() < 1.5, "{level}");
    // A song rendered alone leaves it out; the mix of chosen clips keeps it.
    let alone = |riser: bool| {
        let mut part = Vec::new();
        render_range(
            &cfg,
            &t,
            &RenderRange {
                from: 0,
                frames: s as usize,
                limiter: false,
                clips: Some(Vec::new()),
                riser,
            },
            &mut |_| unreachable!(),
            &mut |l, _| {
                part.extend_from_slice(l);
                Ok(())
            },
        )
        .unwrap();
        part
    };
    assert!(alone(false).iter().all(|&v| v == 0.0));
    assert!(alone(true) == once[..s as usize]);
}

/// Two decks with every effect: reverb sends on both, an echo hold and its cut on deck A, a
/// brake on A and a spin-back on B, the riser on the master. For 70 s tracks.
fn every_effect(sr: u32) -> Timeline {
    let s = u64::from(sr);
    let mut clips: Vec<Clip> = busy_clips(sr);
    for c in &mut clips {
        c.lanes.reverb_send = lane(&[
            (0, 0.0, CurveShape::Linear),
            (50 * s, 0.5, CurveShape::Hold),
        ]);
    }
    let a = &mut clips[0];
    a.lanes.echo_hold = lane(&[
        (52 * s, 0.0, CurveShape::Hold),
        (53 * s, 1.0, CurveShape::Hold),
        (56 * s, 0.0, CurveShape::Hold),
    ]);
    a.lanes.echo_return = lane(&[
        (56 * s, 1.0, CurveShape::Hold),
        (56 * s + 480, 0.0, CurveShape::Hold),
        (57 * s, 1.0, CurveShape::Hold),
    ]);
    a.lanes.varispeed = lane(&[
        (62 * s, 1.02, CurveShape::Linear),
        (63 * s, 0.0, CurveShape::Hold),
    ]);
    // Deck B keeps sounding to its end for the spin-back.
    let b = &mut clips[1];
    b.lanes.varispeed = lane(&[
        (63 * s, 0.98, CurveShape::Linear),
        (63 * s + s / 5, -3.0, CurveShape::Hold),
    ]);
    let mut t = timeline(sr, clips);
    t.master.riser_level = lane(&[
        (40 * s, 0.0, CurveShape::Linear),
        (60 * s, 0.04, CurveShape::Hold),
        (60 * s + s / 4, 0.0, CurveShape::Hold),
    ]);
    t.master.riser_hz = lane(&[
        (40 * s, 200.0, CurveShape::Exponential),
        (60 * s, 8_000.0, CurveShape::Hold),
    ]);
    t
}

fn every_effect_setup() -> (EngineConfig, MediaLibrary, Timeline) {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let mut media = MediaLibrary::new();
    media.insert(id("a"), sine_track(sr, 220.0, 0.4, 70.0));
    media.insert(id("b"), sine_track(sr, 330.0, 0.4, 70.0));
    let t = every_effect(sr);
    (cfg, media, t)
}

#[test]
fn every_effect_renders_the_same_twice_and_live() {
    let (cfg, media, t) = every_effect_setup();
    let frames = 66 * cfg.sample_rate_hz as usize;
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
    let latency = Engine::new(&cfg).latency();
    let fade = (cfg.output.underrun_fade_ms / 1e3 * f64::from(cfg.sample_rate_hz)) as usize + 1;
    let mut worst = 0.0f32;
    for i in fade..frames {
        worst = worst
            .max((out[2 * (latency + i)] - once.left[i]).abs())
            .max((out[2 * (latency + i) + 1] - once.right[i]).abs());
    }
    println!("every effect, live vs offline: max difference {worst:e}");
    assert_eq!(worst, 0.0);
    // Something of each effect is in the render: the reverb tail rings past both decks' ends.
    let sr = cfg.sample_rate_hz as usize;
    assert!(rms(&once.left[65 * sr + sr / 10..65 * sr + sr / 2]) > 1e-4);
}

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

#[cfg(debug_assertions)]
#[test]
fn rendering_every_effect_does_not_allocate() {
    let (cfg, media, t) = every_effect_setup();
    let mut engine = Engine::new(&cfg);
    engine.install(t, &media).unwrap();
    let n = engine.block_frames();
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    for _ in 0..50 {
        engine.render_block(&mut l, &mut r);
    }
    let before = assert_no_alloc::violation_count();
    assert_no_alloc::assert_no_alloc(|| {
        for _ in 0..(66 * cfg.sample_rate_hz as usize / n) {
            engine.render_block(&mut l, &mut r);
        }
    });
    assert_eq!(assert_no_alloc::violation_count() - before, 0);
}

#[test]
fn renders_every_effect_at_least_20x_real_time() {
    let (cfg, media, t) = every_effect_setup();
    let seconds = 66.0;
    let frames = (seconds * f64::from(cfg.sample_rate_hz)) as usize;
    let start = std::time::Instant::now();
    let _ = render(&cfg, &media, t, Vec::new(), frames).unwrap();
    let factor = seconds / start.elapsed().as_secs_f64();
    println!("rendered {seconds} s at {factor:.1}x real time (two decks, every effect)");
    if cfg!(debug_assertions) {
        println!("(debug build: the 20x bar is checked in release, see CI)");
    } else {
        assert!(factor >= 20.0, "{factor:.1}x");
    }
}
