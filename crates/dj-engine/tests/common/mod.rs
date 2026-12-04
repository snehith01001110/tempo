//! Helpers for engine tests.
#![allow(dead_code, clippy::unwrap_used)]

use dj_core::config::EngineConfig;
use dj_core::ids::{Digest, TrackId};
use dj_core::timeline::{
    AutomationLane, Clip, CurveShape, DeckLanes, LanePoint, MasterLanes, MediaRef,
    TIMELINE_SCHEMA_VERSION, Timeline, WarpAnchor, WarpMap,
};
use dj_engine::TrackBuffer;

pub(crate) fn engine_config() -> EngineConfig {
    EngineConfig::default()
}

pub(crate) fn id(name: &str) -> TrackId {
    TrackId(Digest::of_bytes(name.as_bytes()))
}

pub(crate) fn anchor(output_sample: u64, source_frame: f64) -> WarpAnchor {
    WarpAnchor {
        output_sample,
        source_frame,
        jump_to: None,
    }
}

pub(crate) fn clip(deck: u8, name: &str, anchors: Vec<WarpAnchor>, lanes: DeckLanes) -> Clip {
    Clip {
        deck,
        media: MediaRef {
            track_id: id(name),
            path: None,
        },
        trim_db: 0.0,
        warp: WarpMap { anchors },
        lanes,
        sources: None,
    }
}

pub(crate) fn timeline(sr: u32, clips: Vec<Clip>) -> Timeline {
    Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: sr,
        revision: 1,
        start_sample: 0,
        clips,
        master: MasterLanes::default(),
    }
}

pub(crate) fn single_clip(
    sr: u32,
    name: &str,
    anchors: Vec<WarpAnchor>,
    lanes: DeckLanes,
) -> Timeline {
    timeline(sr, vec![clip(0, name, anchors, lanes)])
}

/// Clicks (2 ms Hann-windowed 3 kHz bursts) every beat; returns the burst centres in frames.
pub(crate) fn click_track(
    sr: u32,
    bpm: f64,
    seconds: f64,
    offset_s: f64,
) -> (TrackBuffer, Vec<f64>) {
    let n = (seconds * f64::from(sr)) as usize;
    let mut left = vec![0.0f32; n];
    let burst = (0.002 * f64::from(sr)) as usize;
    let mut centres = Vec::new();
    let mut t = offset_s;
    while t + 0.01 < seconds {
        let start = (t * f64::from(sr)).round() as usize;
        for i in 0..burst {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / burst as f64).cos();
            let s = (2.0 * std::f64::consts::PI * 3_000.0 * i as f64 / f64::from(sr)).sin();
            left[start + i] = (0.8 * w * s) as f32;
        }
        centres.push(start as f64 + burst as f64 / 2.0);
        t += 60.0 / bpm;
    }
    (
        TrackBuffer {
            right: left.clone(),
            left,
        },
        centres,
    )
}

/// Burst centres in a rendered signal: energy centroids of local energy maxima.
pub(crate) fn click_times(x: &[f32], sr: u32) -> Vec<f64> {
    let w = (0.001 * f64::from(sr)) as usize;
    let energy: Vec<f64> = (0..x.len())
        .map(|i| {
            let lo = i.saturating_sub(w);
            let hi = (i + w).min(x.len());
            x[lo..hi]
                .iter()
                .map(|&v| f64::from(v) * f64::from(v))
                .sum::<f64>()
        })
        .collect();
    let max = energy.iter().copied().fold(0.0, f64::max);
    let gap = (0.05 * f64::from(sr)) as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i < energy.len() {
        if energy[i] > 0.2 * max {
            // Local window around this event.
            let end = (i + gap / 2).min(energy.len());
            let peak = (i..end)
                .max_by(|&a, &b| energy[a].total_cmp(&energy[b]))
                .unwrap();
            let lo = peak.saturating_sub(3 * w);
            let hi = (peak + 3 * w).min(x.len());
            let (mut num, mut den) = (0.0, 0.0);
            for (k, &v) in x[lo..hi].iter().enumerate() {
                let e = f64::from(v) * f64::from(v);
                num += e * (lo + k) as f64;
                den += e;
            }
            out.push(num / den.max(1e-30));
            i = peak + gap;
        } else {
            i += 1;
        }
    }
    out
}

/// Output time at which `source` frame plays (inverse of the warp map).
pub(crate) fn output_time_of(warp: &WarpMap, source: f64) -> Option<f64> {
    warp.anchors.windows(2).find_map(|p| {
        let (a, b) = (p[0], p[1]);
        (source >= a.source_frame && source <= b.source_frame).then(|| {
            let x = (source - a.source_frame) / (b.source_frame - a.source_frame);
            a.output_sample as f64 + x * (b.output_sample - a.output_sample) as f64
        })
    })
}

pub(crate) fn sine_track(sr: u32, hz: f64, amp: f64, seconds: f64) -> TrackBuffer {
    let n = (seconds * f64::from(sr)) as usize;
    let left: Vec<f32> = (0..n)
        .map(|i| (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(sr)).sin()) as f32)
        .collect();
    TrackBuffer {
        right: left.clone(),
        left,
    }
}

pub(crate) fn max_abs_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// Lowest and highest windowed RMS relative to `nominal_rms`, in dB.
pub(crate) fn rms_range_db(x: &[f32], window: usize, nominal_rms: f64) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for chunk in x.chunks(window) {
        if chunk.len() < window {
            continue;
        }
        let rms = (chunk
            .iter()
            .map(|&v| f64::from(v) * f64::from(v))
            .sum::<f64>()
            / chunk.len() as f64)
            .sqrt();
        let db = 20.0 * (rms / nominal_rms).log10();
        lo = lo.min(db);
        hi = hi.max(db);
    }
    (lo, hi)
}

fn lane(points: &[(u64, f32, CurveShape)]) -> Option<AutomationLane> {
    Some(AutomationLane {
        points: points
            .iter()
            .map(|&(at, value, shape)| LanePoint { at, value, shape })
            .collect(),
    })
}

/// Two decks for 65 s: both stretched, one pitch-shifted, with EQ, filters, echo and fades.
pub(crate) fn busy_clips(sr: u32) -> Vec<Clip> {
    let s = u64::from(sr);
    let f = f64::from(sr);
    let a = clip(
        0,
        "a",
        vec![anchor(0, 0.0), anchor(65 * s, 65.0 * f * 1.02)],
        DeckLanes {
            eq_low: lane(&[
                (0, 1.0, CurveShape::Linear),
                (30 * s, 0.0, CurveShape::Hold),
            ]),
            hpf_hz: lane(&[
                (0, 20.0, CurveShape::Exponential),
                (40 * s, 2_000.0, CurveShape::Hold),
            ]),
            echo_send: lane(&[
                (0, 0.0, CurveShape::Linear),
                (50 * s, 0.6, CurveShape::Hold),
            ]),
            echo_feedback: lane(&[(0, 0.5, CurveShape::Hold)]),
            echo_delay_samples: lane(&[(0, (0.375 * f) as f32, CurveShape::Hold)]),
            gain: lane(&[
                (60 * s, 1.0, CurveShape::EqualPower),
                (64 * s, 0.0, CurveShape::Hold),
            ]),
            ..DeckLanes::default()
        },
    );
    let b = clip(
        1,
        "b",
        vec![anchor(0, 0.0), anchor(65 * s, 65.0 * f * 0.98)],
        DeckLanes {
            pitch_semitones: lane(&[(0, 1.0, CurveShape::Hold)]),
            lpf_hz: lane(&[
                (0, 20_000.0, CurveShape::Exponential),
                (40 * s, 500.0, CurveShape::Hold),
            ]),
            eq_high: lane(&[(0, 0.5, CurveShape::Hold)]),
            gain: lane(&[
                (0, 0.0, CurveShape::EqualPower),
                (4 * s, 1.0, CurveShape::Hold),
            ]),
            ..DeckLanes::default()
        },
    );
    vec![a, b]
}

/// Anchors at a constant `ratio` from `(0, 0)`: plays up to source frame `from`, loops
/// `[from, from + len)` `passes` times (each pass but the last ends with a jump back to
/// `from`), then plays on up to output sample `end` (ADR 0025).
pub(crate) fn looping_anchors(
    ratio: f64,
    from: u64,
    len: u64,
    passes: usize,
    end: u64,
) -> Vec<WarpAnchor> {
    let out_of = |frames: u64| (frames as f64 / ratio).round() as u64;
    let mut anchors = vec![anchor(0, 0.0), anchor(out_of(from), from as f64)];
    let mut out = out_of(from);
    let tail = (from + len) as f64;
    for k in 0..passes {
        out += out_of(len);
        if k + 1 < passes {
            anchors.push(WarpAnchor::jump(out, tail, from as f64));
        } else {
            anchors.push(anchor(out, tail));
        }
    }
    if end > out {
        anchors.push(anchor(end, tail + (end - out) as f64 * ratio));
    }
    anchors
}

/// [`busy_clips`] with loops: deck A loops half a second 90 times, deck B (pitch-shifted)
/// 0.375 s 120 times, then both play on. For 30 s tracks.
pub(crate) fn busy_looping_clips(sr: u32) -> Vec<Clip> {
    let s = u64::from(sr);
    let mut clips = busy_clips(sr);
    clips[0].warp.anchors = looping_anchors(1.02, s, s / 2, 90, 65 * s);
    clips[1].warp.anchors = looping_anchors(0.98, 2 * s, 3 * s / 8, 120, 65 * s);
    clips
}
