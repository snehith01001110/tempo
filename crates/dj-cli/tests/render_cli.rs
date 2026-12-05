//! `dj render` end to end: a hand-written timeline, files at two sample rates, a WAV out.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::Command;

use dj_core::timeline::{
    AutomationLane, Clip, CurveShape, DeckLanes, LanePoint, MasterLanes, MediaRef,
    TIMELINE_SCHEMA_VERSION, Timeline, WarpAnchor, WarpMap,
};

const OUT_RATE: f64 = 48_000.0;

/// Writes clicks (2 ms bursts of `carrier_hz`) every beat; returns click centres in seconds.
fn write_clicks(
    path: &Path,
    rate: u32,
    bpm: f64,
    seconds: f64,
    offset_s: f64,
    carrier_hz: f64,
) -> Vec<f64> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let n = (seconds * f64::from(rate)) as usize;
    let mut x = vec![0.0f64; n];
    let burst = (0.002 * f64::from(rate)) as usize;
    let mut centres = Vec::new();
    let mut t = offset_s;
    while t + 0.01 < seconds {
        let start = (t * f64::from(rate)).round() as usize;
        for i in 0..burst {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / burst as f64).cos();
            let s = (2.0 * std::f64::consts::PI * carrier_hz * i as f64 / f64::from(rate)).sin();
            x[start + i] = 0.5 * w * s;
        }
        centres.push((start as f64 + burst as f64 / 2.0) / f64::from(rate));
        t += 60.0 / bpm;
    }
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for v in x {
        let s = (v * 32_767.0).round() as i16;
        w.write_sample(s).unwrap();
        w.write_sample(s).unwrap();
    }
    w.finalize().unwrap();
    centres
}

/// Energy-centroid times (seconds) of bursts in a signal.
fn click_times(x: &[f32], rate: f64) -> Vec<f64> {
    let w = (0.001 * rate) as usize;
    let gap = (0.05 * rate) as usize;
    let max = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let mut out = Vec::new();
    let mut i = 0;
    while i < x.len() {
        if x[i].abs() > 0.3 * max {
            let lo = i.saturating_sub(3 * w);
            let hi = (i + 4 * w).min(x.len());
            let (mut num, mut den) = (0.0, 0.0);
            for (k, &v) in x[lo..hi].iter().enumerate() {
                let e = f64::from(v) * f64::from(v);
                num += e * (lo + k) as f64;
                den += e;
            }
            out.push(num / den / rate);
            i += gap;
        } else {
            i += 1;
        }
    }
    out
}

fn anchor(t_s: f64, source_s: f64) -> WarpAnchor {
    WarpAnchor {
        output_sample: (t_s * OUT_RATE).round() as u64,
        source_frame: source_s * OUT_RATE,
        jump_to: None,
    }
}

#[test]
fn render_mixes_two_synced_tracks_from_a_timeline() {
    let tmp = tempfile::tempdir().unwrap();
    let a_path = tmp.path().join("a.wav");
    let b_path = tmp.path().join("b.wav");
    // A at 44.1 kHz (resampled on load), B at the engine rate.
    // Different carriers, so the two decks' clicks add in energy whatever their phase.
    let a_clicks = write_clicks(&a_path, 44_100, 120.0, 16.0, 0.2, 3_000.0);
    let b_clicks = write_clicks(&b_path, 48_000, 126.0, 16.0, 0.3, 1_500.0);
    let a_id = dj_library::hash_file(&a_path).unwrap();
    let b_id = dj_library::hash_file(&b_path).unwrap();

    // A plays natively for 12 s. B's beat k lands on A's beat 8 + k, for 12 beats, then B
    // continues at that tempo; B fades in over A's beats 8..12.
    let b_anchors: Vec<WarpAnchor> = (0..=12)
        .map(|k| anchor(a_clicks[8 + k], b_clicks[k]))
        .collect();
    let fade_in = AutomationLane {
        points: vec![
            LanePoint {
                at: anchor(a_clicks[8], 0.0).output_sample,
                value: 0.0,
                shape: CurveShape::EqualPower,
            },
            LanePoint {
                at: anchor(a_clicks[12], 0.0).output_sample,
                value: 1.0,
                shape: CurveShape::Hold,
            },
        ],
    };
    let timeline = Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: 48_000,
        revision: 1,
        start_sample: 0,
        clips: vec![
            Clip {
                deck: 0,
                media: MediaRef {
                    track_id: a_id,
                    path: Some("a.wav".into()),
                },
                trim_db: -6.0,
                warp: WarpMap {
                    anchors: vec![anchor(0.0, 0.0), anchor(a_clicks[20], a_clicks[20])],
                },
                lanes: DeckLanes::default(),
                sources: None,
            },
            Clip {
                deck: 1,
                media: MediaRef {
                    track_id: b_id,
                    path: Some("b.wav".into()),
                },
                trim_db: -6.0,
                warp: WarpMap { anchors: b_anchors },
                lanes: DeckLanes {
                    gain: Some(fade_in),
                    ..DeckLanes::default()
                },
                sources: None,
            },
        ],
        master: MasterLanes::default(),
    };
    let tl_path = tmp.path().join("set.json");
    std::fs::write(&tl_path, timeline.to_json().unwrap()).unwrap();
    let out_path = tmp.path().join("out.wav");
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .args(["render", "--timeline"])
        .arg(&tl_path)
        .arg(&out_path)
        .args(["--tail", "0.5"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("rendered"), "{stdout}");

    let mut reader = hound::WavReader::open(&out_path).unwrap();
    assert_eq!(reader.spec().sample_rate, 48_000);
    assert_eq!(reader.spec().channels, 2);
    let left: Vec<f32> = reader
        .samples::<f32>()
        .step_by(2)
        .map(Result::unwrap)
        .collect();
    let expected_len = ((a_clicks[20] + 0.5) * OUT_RATE).round() as usize;
    assert!(
        left.len().abs_diff(expected_len) <= 1,
        "{} vs {expected_len}",
        left.len()
    );

    // Every click of A (resampled) lands at its time, and B's clicks coincide with A's while
    // both play: one click per beat, not a flam.
    let found = click_times(&left, OUT_RATE);
    let mut worst = 0.0f64;
    for &t in &a_clicks[1..20] {
        let nearest = found
            .iter()
            .map(|f| (f - t).abs())
            .fold(f64::INFINITY, f64::min);
        worst = worst.max(nearest);
    }
    println!("worst click error {:.3} ms over {} beats", worst * 1e3, 19);
    assert!(worst < 0.002, "{:.3} ms", worst * 1e3);
    assert_eq!(
        found
            .iter()
            .filter(|&&f| f > 0.1 && f < a_clicks[20] - 0.1)
            .count(),
        20
    );
    // No flam: around each beat where B is audible, nothing but the click itself.
    let energy = |from: f64, to: f64| -> f64 {
        let (a, b) = ((from * OUT_RATE) as usize, (to * OUT_RATE) as usize);
        left[a..b]
            .iter()
            .map(|&v| f64::from(v) * f64::from(v))
            .sum()
    };
    let mut worst_ratio = 0.0f64;
    for &t in &a_clicks[10..20] {
        let click = energy(t - 0.003, t + 0.003);
        let around = energy(t - 0.045, t - 0.003) + energy(t + 0.003, t + 0.045);
        worst_ratio = worst_ratio.max(around / click);
    }
    println!(
        "worst energy near a beat, relative to the click: {:.1} dB",
        10.0 * worst_ratio.log10()
    );
    assert!(worst_ratio < 0.01, "a flam: {worst_ratio}");
    // B is really playing: clicks carry about twice A's energy once B is at full level.
    let mean_click = |beats: &[f64]| {
        beats
            .iter()
            .map(|&t| energy(t - 0.003, t + 0.003))
            .sum::<f64>()
            / beats.len() as f64
    };
    let both = mean_click(&a_clicks[13..20]) / mean_click(&a_clicks[2..8]);
    println!("click energy with both decks / A alone: {both:.2}");
    assert!(both > 1.6 && both < 2.5, "{both}");

    // A part of the timeline (TX-13: one transition of a set, for the listening pack): the
    // same samples as the whole render over that span.
    let part_path = tmp.path().join("part.wav");
    let (from, seconds) = (2.0, 3.0);
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .args(["render", "--timeline"])
        .arg(&tl_path)
        .arg(&part_path)
        .args(["--from", "2", "--seconds", "3"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let part: Vec<f32> = hound::WavReader::open(&part_path)
        .unwrap()
        .samples::<f32>()
        .step_by(2)
        .map(Result::unwrap)
        .collect();
    assert_eq!(part.len(), (seconds * OUT_RATE) as usize);
    let at = (from * OUT_RATE) as usize;
    let worst = part
        .iter()
        .zip(&left[at..])
        .map(|(p, w)| (p - w).abs())
        .fold(0.0f32, f32::max);
    println!("part against the whole render: worst sample difference {worst:.2e}");
    assert!(worst < 1e-4, "{worst}");
}

#[test]
fn render_refuses_a_path_whose_content_does_not_match() {
    let tmp = tempfile::tempdir().unwrap();
    let a_path = tmp.path().join("a.wav");
    write_clicks(&a_path, 48_000, 120.0, 2.0, 0.1, 3_000.0);
    let other = tmp.path().join("other.wav");
    write_clicks(&other, 48_000, 121.0, 2.0, 0.1, 3_000.0);
    let timeline = Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: 48_000,
        revision: 1,
        start_sample: 0,
        clips: vec![Clip {
            deck: 0,
            media: MediaRef {
                track_id: dj_library::hash_file(&other).unwrap(),
                path: Some("a.wav".into()),
            },
            trim_db: 0.0,
            warp: WarpMap {
                anchors: vec![anchor(0.0, 0.0), anchor(1.0, 1.0)],
            },
            lanes: DeckLanes::default(),
            sources: None,
        }],
        master: MasterLanes::default(),
    };
    let tl_path = tmp.path().join("set.json");
    std::fs::write(&tl_path, timeline.to_json().unwrap()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .args(["render", "--timeline"])
        .arg(&tl_path)
        .arg(tmp.path().join("out.wav"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("content hash"), "{stderr}");
}
