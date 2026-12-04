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

/// A deterministic broadband signal: tones and a little noise, `seconds` long.
fn busy(sr: u32, seed: u32, seconds: f64) -> Vec<f32> {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    (0..(seconds * f64::from(sr)) as usize)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let noise = (f64::from(x) / f64::from(u32::MAX) - 0.5) * 0.1;
            let t = i as f64 / f64::from(sr);
            let f = 110.0 * f64::from(seed + 1);
            (0.15 * (2.0 * std::f64::consts::PI * f * t).sin() + noise) as f32
        })
        .collect()
}

/// A track of `seconds` with three stems and `other`, summing to the mix sample for sample.
struct Split {
    mix: TrackBuffer,
    stems: [TrackBuffer; 4],
}

fn split(sr: u32, seconds: f64) -> Split {
    let parts: Vec<Vec<f32>> = (0..4).map(|k| busy(sr, k, seconds)).collect();
    let mix: Vec<f32> = (0..parts[0].len())
        .map(|i| parts.iter().map(|p| p[i]).sum())
        .collect();
    // `other` as the store derives it: the mix minus the three others.
    let mut other = mix.clone();
    for p in &parts[..3] {
        for (o, v) in other.iter_mut().zip(p) {
            *o -= v;
        }
    }
    let buf = |v: &[f32]| TrackBuffer {
        left: v.to_vec(),
        right: v.to_vec(),
    };
    Split {
        mix: buf(&mix),
        stems: [buf(&parts[0]), buf(&parts[1]), buf(&parts[2]), buf(&other)],
    }
}

impl Split {
    /// The stems over track frames `[start, end)` only.
    fn window(&self, start: usize, end: usize) -> dj_engine::StemWindow {
        dj_engine::StemWindow {
            start: start as u64,
            stems: std::array::from_fn(|k| {
                Some(TrackBuffer {
                    left: self.stems[k].left[start..end].to_vec(),
                    right: self.stems[k].right[start..end].to_vec(),
                })
            }),
        }
    }

    fn whole(&self) -> StemBuffers {
        StemBuffers::from_windows(vec![self.window(0, self.mix.frames())])
    }
}

fn vocal_dip(sr: u32, from_s: f64, to_s: f64) -> DeckLanes {
    let at = |s: f64| (s * f64::from(sr)) as u64;
    let point = |t: f64, value: f32, shape: CurveShape| LanePoint {
        at: at(t),
        value,
        shape,
    };
    DeckLanes {
        stems: Some(StemLanes {
            vocals: Some(AutomationLane {
                points: vec![
                    point(0.0, 1.0, CurveShape::Hold),
                    point(from_s, 1.0, CurveShape::Linear),
                    point(from_s + 1.0, 0.0, CurveShape::Hold),
                    point(to_s - 1.0, 0.0, CurveShape::Linear),
                    point(to_s, 1.0, CurveShape::Hold),
                ],
            }),
            ..StemLanes::default()
        }),
        ..DeckLanes::default()
    }
}

/// Largest difference in level, dB, between `a` and `b` in 50 ms pieces over a second each
/// side of each of `edges` (output seconds).
fn level_steps_db(a: &[f32], b: &[f32], sr: u32, edges: &[f64]) -> f64 {
    let piece = (0.05 * f64::from(sr)) as usize;
    let rms = |x: &[f32]| {
        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64)
            .sqrt()
            .max(1e-9)
    };
    let mut worst = 0.0f64;
    for &edge in edges {
        let centre = (edge * f64::from(sr)) as usize;
        let mut at = centre.saturating_sub(20 * piece);
        while at + piece <= (centre + 20 * piece).min(a.len()) {
            let d = 20.0 * (rms(&a[at..at + piece]) / rms(&b[at..at + piece])).log10();
            worst = worst.max(d.abs());
            at += piece;
        }
    }
    worst
}

/// Largest difference between two renders, dB of full scale.
fn residual_db(a: &[f32], b: &[f32]) -> f64 {
    let worst = a
        .iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0f32, f32::max);
    20.0 * f64::from(worst).max(1e-12).log10()
}

/// ST-05: the stems are loaded as windows only where a lane moves a stem; outside them the
/// deck plays the mix. Across a window's edge the output equals the mix-only render, and with
/// a stem moving inside the window it equals the render with whole stems, on both the bypass
/// and the stretched path.
#[test]
fn stem_windows_change_nothing_at_their_edges() {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = f64::from(sr);
    let seconds = 30.0;
    let track = split(sr, seconds + 2.0);
    let frames = (seconds * s) as usize;
    let render_with = |lanes: DeckLanes, ratio: f64, stems: Option<StemBuffers>| {
        let mut media = MediaLibrary::new();
        media.insert(id("t"), track.mix.clone());
        if let Some(st) = stems {
            media.insert_stems(id("t"), st);
        }
        let t = single_clip(
            sr,
            "t",
            vec![anchor(0, 0.0), anchor(frames as u64, seconds * s * ratio)],
            lanes,
        );
        render(&cfg, &media, t, Vec::new(), frames).unwrap()
    };
    // Unity stem lanes, stems for 10 to 20 s only: the edges at 10 and 20 s.
    let unity = vocal_dip(sr, 100.0, 200.0);
    let window = StemBuffers::from_windows(vec![track.window(10 * sr as usize, 20 * sr as usize)]);
    // The bypass path: sample for sample.
    let mixed = render_with(DeckLanes::default(), 1.0, None);
    let windowed = render_with(unity.clone(), 1.0, Some(window.clone()));
    let r = residual_db(&mixed.left, &windowed.left);
    println!("native: windowed stems at unity against the mix: {r:.1} dB");
    assert!(r < -90.0, "{r:.1} dB");
    // The stretched path: the stretcher's phase drifts with the last bits of its input (whole
    // stems against the mix differ the same way, ST-04), so across each edge the level is
    // compared, 50 ms at a time.
    let mixed = render_with(DeckLanes::default(), 1.02, None);
    let windowed = render_with(unity.clone(), 1.02, Some(window.clone()));
    let worst = level_steps_db(&mixed.left, &windowed.left, sr, &[10.0, 20.0]);
    println!(
        "stretched: windowed stems at unity against the mix, level across the edges within {worst:.2} dB"
    );
    assert!(worst < 0.5, "{worst:.2} dB");
    // A vocal dip from 12 to 18 s: the windows the engine asks for, against whole stems.
    let dip = vocal_dip(sr, 12.0, 18.0);
    for ratio in [1.0, 1.02] {
        let clip = single_clip(
            sr,
            "t",
            vec![anchor(0, 0.0), anchor(frames as u64, seconds * s * ratio)],
            dip.clone(),
        )
        .clips
        .remove(0);
        let spans = dj_engine::stem_windows(&clip, sr, track.mix.frames() as u64);
        println!("ratio {ratio}: windows {spans:?}");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].needed_from, (12.0 * s) as u64);
        let (a, b) = (spans[0].start, spans[0].end);
        let windowed = StemBuffers::from_windows(vec![track.window(a as usize, b as usize)]);
        let whole = render_with(dip.clone(), ratio, Some(track.whole()));
        let part = render_with(dip.clone(), ratio, Some(windowed));
        if ratio == 1.0 {
            let r = residual_db(&whole.left, &part.left);
            println!("native: windowed against whole stems, vocals dipped: {r:.1} dB");
            assert!(r < -90.0, "{r:.1} dB");
        } else {
            let edges = [a as f64 / s / ratio, b as f64 / s / ratio];
            let worst = level_steps_db(&whole.left, &part.left, sr, &edges);
            println!(
                "stretched: windowed against whole stems, vocals dipped, level across the edges within {worst:.2} dB"
            );
            assert!(worst < 0.5, "{worst:.2} dB");
        }
        // And the dip is there: the vocals' tone is gone mid-dip.
        let mid = &part.left[(14.5 * s) as usize..(15.5 * s) as usize];
        let mixed = &render_with(DeckLanes::default(), ratio, None).left
            [(14.5 * s) as usize..(15.5 * s) as usize];
        assert!(
            residual_db(mid, mixed) > -40.0,
            "the dip changes the output"
        );
    }
}

/// The windows a clip asks for follow its lanes through its warp map: margins, merging, a
/// lane away from 1 at its end, and a loop.
#[test]
fn stem_windows_follow_lanes_and_warp() {
    let sr = 48_000;
    let s = f64::from(sr);
    let at = |x: f64| (x * s) as u64;
    let frames = |x: f64| (x * s) as u64;
    // Native from source 30 s, output 0 to 60 s; dips at 10-14 s and 18-20 s merge (margins
    // of 2 s), the lane ends at 0.5 from 50 s on.
    let lane = AutomationLane {
        points: vec![
            LanePoint {
                at: at(10.0),
                value: 1.0,
                shape: CurveShape::Linear,
            },
            LanePoint {
                at: at(12.0),
                value: 0.0,
                shape: CurveShape::Linear,
            },
            LanePoint {
                at: at(14.0),
                value: 1.0,
                shape: CurveShape::Hold,
            },
            LanePoint {
                at: at(18.0),
                value: 1.0,
                shape: CurveShape::Linear,
            },
            LanePoint {
                at: at(20.0),
                value: 1.0,
                shape: CurveShape::Hold,
            },
            LanePoint {
                at: at(50.0),
                value: 0.5,
                shape: CurveShape::Hold,
            },
        ],
    };
    let mut lanes = DeckLanes {
        stems: Some(StemLanes {
            drums: Some(lane),
            ..StemLanes::default()
        }),
        ..DeckLanes::default()
    };
    let native = single_clip(
        sr,
        "t",
        vec![anchor(0, 30.0 * s), anchor(at(60.0), 90.0 * s)],
        lanes.clone(),
    )
    .clips
    .remove(0);
    let spans = dj_engine::stem_windows(&native, sr, frames(200.0));
    let ranges: Vec<(u64, u64)> = spans.iter().map(|s| (s.start, s.end)).collect();
    // 10-14 s (the 18-20 s segment stays at 1), and from 20 s on: 20-50 s is a segment from
    // 1 to 0.5, and the lane holds 0.5 to the clip's end.
    assert_eq!(
        ranges,
        vec![
            (frames(38.0), frames(46.0)),
            (frames(48.0), frames(90.0) + 2 * sr as u64)
        ]
    );
    assert_eq!(spans[0].needed_from, at(10.0));
    assert_eq!(spans[0].needed_until, at(16.0));
    assert_eq!(spans[1].needed_from, at(20.0));
    assert_eq!(spans[1].needed_until, at(60.0));
    // Clamped to the track.
    let short = dj_engine::stem_windows(&native, sr, frames(80.0));
    assert_eq!(short.last().unwrap().end, frames(80.0));
    // A loop inside the dip: output 10 to 14 s plays source 40-42 s twice.
    let mut looped = native.clone();
    looped.warp.anchors = vec![
        anchor(0, 30.0 * s),
        dj_engine_jump(at(12.0), 42.0 * s, 40.0 * s),
        anchor(at(60.0), 88.0 * s),
    ];
    let spans = dj_engine::stem_windows(&looped, sr, frames(200.0));
    assert_eq!((spans[0].start, spans[0].end), (frames(38.0), frames(44.0)));
    // No stem lanes, or lanes at 1: nothing.
    lanes.stems = Some(StemLanes::default());
    let mut plain = native.clone();
    plain.lanes = lanes;
    assert!(dj_engine::stem_windows(&plain, sr, frames(200.0)).is_empty());
    // A clip that names its stems (EN-02) needs them over all it plays; naming all four is
    // the whole track and needs nothing.
    let mut vocal = plain.clone();
    vocal.sources = Some(vec![dj_core::stems::Stem::Vocals]);
    let spans = dj_engine::stem_windows(&vocal, sr, frames(200.0));
    let ranges: Vec<(u64, u64)> = spans.iter().map(|s| (s.start, s.end)).collect();
    assert_eq!(ranges, vec![(frames(28.0), frames(92.0))]);
    assert_eq!((spans[0].needed_from, spans[0].needed_until), (0, at(60.0)));
    vocal.sources = Some(dj_core::stems::Stem::ALL.to_vec());
    assert!(dj_engine::stem_windows(&vocal, sr, frames(200.0)).is_empty());
}

fn dj_engine_jump(output_sample: u64, from: f64, to: f64) -> dj_core::timeline::WarpAnchor {
    dj_core::timeline::WarpAnchor {
        output_sample,
        source_frame: from,
        jump_to: Some(to),
    }
}

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

/// Two decks reading stem windows, stretched, crossing window edges, and a song split over two
/// more decks: no allocation.
#[cfg(debug_assertions)]
#[test]
fn rendering_stem_windows_does_not_allocate() {
    let (cfg, media, t) = windowed_set();
    let mut engine = dj_engine::Engine::new(&cfg);
    engine.install(t, &media).unwrap();
    let n = engine.block_frames();
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    for _ in 0..50 {
        engine.render_block(&mut l, &mut r);
    }
    let before = assert_no_alloc::violation_count();
    assert_no_alloc::assert_no_alloc(|| {
        for _ in 0..(24 * cfg.sample_rate_hz as usize / n) {
            engine.render_block(&mut l, &mut r);
        }
    });
    assert_eq!(assert_no_alloc::violation_count() - before, 0);
}

/// Two overlapping clips, one native and one stretched, each with a vocal dip and its stems
/// as the windows the engine asks for; and a third song split over two more decks (EN-02).
fn windowed_set() -> (
    dj_core::config::EngineConfig,
    MediaLibrary,
    dj_core::timeline::Timeline,
) {
    let cfg = engine_config();
    let sr = cfg.sample_rate_hz;
    let s = f64::from(sr);
    let at = |x: f64| (x * s) as u64;
    let mut media = MediaLibrary::new();
    let a = single_clip(
        sr,
        "a",
        vec![anchor(0, 0.0), anchor(at(30.0), 30.0 * s)],
        vocal_dip(sr, 8.0, 20.0),
    )
    .clips
    .remove(0);
    let mut b = single_clip(
        sr,
        "b",
        vec![anchor(at(5.0), 0.0), anchor(at(30.0), 25.0 * s * 1.03)],
        vocal_dip(sr, 6.0, 16.0),
    )
    .clips
    .remove(0);
    b.deck = 1;
    // Its lanes start with it, at 5 s.
    if let Some(l) = b.lanes.stems.as_mut().and_then(|st| st.vocals.as_mut()) {
        for p in &mut l.points {
            p.at += at(5.0);
        }
    }
    for (name, clip) in [("a", &a), ("b", &b)] {
        let track = split(sr, 34.0);
        let spans = dj_engine::stem_windows(clip, sr, track.mix.frames() as u64);
        let windows = spans
            .iter()
            .map(|w| track.window(w.start as usize, w.end as usize))
            .collect();
        media.insert(id(name), track.mix.clone());
        media.insert_stems(id(name), StemBuffers::from_windows(windows));
    }
    // A third song split over decks 2 and 3 (EN-02): its vocal with an echo, the rest dry.
    let vocal = dj_core::timeline::Clip {
        deck: 2,
        sources: Some(vec![dj_core::stems::Stem::Vocals]),
        lanes: DeckLanes {
            echo_send: Some(AutomationLane::constant(0.5)),
            echo_feedback: Some(AutomationLane::constant(0.5)),
            echo_delay_samples: Some(AutomationLane::constant(0.25 * s as f32)),
            ..DeckLanes::default()
        },
        ..single_clip(
            sr,
            "c",
            vec![anchor(0, 0.0), anchor(at(30.0), 30.0 * s)],
            DeckLanes::default(),
        )
        .clips
        .remove(0)
    };
    let rest = dj_core::timeline::Clip {
        deck: 3,
        sources: Some(vec![
            dj_core::stems::Stem::Drums,
            dj_core::stems::Stem::Bass,
            dj_core::stems::Stem::Other,
        ]),
        lanes: DeckLanes::default(),
        ..vocal.clone()
    };
    let track = split(sr, 34.0);
    media.insert(id("c"), track.mix.clone());
    media.insert_stems(id("c"), track.whole());
    (cfg, media, timeline(sr, vec![a, b, vocal, rest]))
}

#[test]
fn renders_stem_windows_at_least_20x_real_time() {
    let (cfg, media, t) = windowed_set();
    let seconds = 30.0;
    let frames = (seconds * f64::from(cfg.sample_rate_hz)) as usize;
    let start = std::time::Instant::now();
    let _ = render(&cfg, &media, t, Vec::new(), frames).unwrap();
    let factor = seconds / start.elapsed().as_secs_f64();
    println!("rendered {seconds} s at {factor:.1}x real time (two decks, stem windows)");
    if !cfg!(debug_assertions) {
        assert!(factor >= 20.0, "{factor:.1}x");
    }
}
