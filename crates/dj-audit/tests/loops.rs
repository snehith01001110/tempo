//! EN-01 (ADR 0025): a fixture looped inside one clip, measured with the audit's own S17.
//!
//! A loop of 4 beats played 16 times, natively and stretched; a roll of 4, 2, 1 and ½ beat.
//! Every seam is measured with [`seam_rise_db`] at the middle of the jump's crossfade, and the
//! beat after the last pass is compared with where an unlooped clip plays the same beat.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use dj_audit::metrics::{Gates, seam_rise_db};
use dj_core::config::EngineConfig;
use dj_core::ids::{Digest, TrackId};
use dj_core::timeline::{
    Clip, DeckLanes, MasterLanes, MediaRef, TIMELINE_SCHEMA_VERSION, Timeline, WarpAnchor, WarpMap,
};
use dj_engine::{MediaLibrary, TrackBuffer, render};

/// Source seconds played before the loop starts.
const LEAD_S: f64 = 4.0;

struct Fixture {
    cfg: EngineConfig,
    media: MediaLibrary,
    id: TrackId,
    /// Source frames of the beats (rounded to whole frames).
    beats: Vec<u64>,
    /// Index of the downbeat the loop starts on.
    first: usize,
}

fn fixture() -> Fixture {
    let cfg = EngineConfig::default();
    let spec = dj_fixtures::find("house_48k_124").unwrap();
    let song = dj_fixtures::render(&spec);
    assert_eq!(song.truth.sample_rate_hz, cfg.sample_rate_hz);
    let sr = f64::from(cfg.sample_rate_hz);
    let beats: Vec<u64> = song
        .truth
        .beats
        .iter()
        .map(|b| (b.time_s * sr).round() as u64)
        .collect();
    // A downbeat in the body, at least 30 s in.
    let first = song
        .truth
        .beats
        .iter()
        .position(|b| b.time_s > 30.0 && b.beat_in_bar == 1)
        .unwrap();
    let id = TrackId(Digest::of_bytes(b"looped fixture"));
    let mut media = MediaLibrary::new();
    media.insert(
        id,
        TrackBuffer {
            left: song.left,
            right: song.right,
        },
    );
    Fixture {
        cfg,
        media,
        id,
        beats,
        first,
    }
}

fn timeline(id: TrackId, sr: u32, anchors: Vec<WarpAnchor>) -> Timeline {
    Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: sr,
        revision: 1,
        start_sample: 0,
        clips: vec![Clip {
            deck: 0,
            media: MediaRef {
                track_id: id,
                path: None,
            },
            trim_db: 0.0,
            warp: WarpMap { anchors },
            lanes: DeckLanes::default(),
            sources: None,
        }],
        master: MasterLanes::default(),
    }
}

/// A clip that plays from `LEAD_S` before `l0` at `ratio`, then loops `[l0, l0 + lens[k])` once
/// per entry of `lens` (each pass ends with a jump back to `l0`), then plays on from
/// `l0 + last length` for `tail` source frames. Returns the anchors, the output samples of the
/// jumps, and the output sample where the material after the last pass starts.
fn looped(
    sr: f64,
    ratio: f64,
    l0: u64,
    lens: &[u64],
    tail: u64,
) -> (Vec<WarpAnchor>, Vec<u64>, u64) {
    let lead = (LEAD_S * sr) as u64;
    let out_of = |frames: u64| (frames as f64 / ratio).round() as u64;
    let mut anchors = vec![WarpAnchor::new(0, (l0 - lead) as f64)];
    let mut out = out_of(lead);
    anchors.push(WarpAnchor::new(out, l0 as f64));
    let mut jumps = Vec::new();
    for (k, &len) in lens.iter().enumerate() {
        out += out_of(len);
        let end = (l0 + len) as f64;
        if k + 1 < lens.len() {
            anchors.push(WarpAnchor::jump(out, end, l0 as f64));
            jumps.push(out);
        } else {
            anchors.push(WarpAnchor::new(out, end));
        }
    }
    let after = out;
    let last = l0 + lens.last().copied().unwrap_or(0);
    anchors.push(WarpAnchor::new(out + out_of(tail), (last + tail) as f64));
    (anchors, jumps, after)
}

/// The same clip without the loop: from `LEAD_S` before `l0` straight on.
fn unlooped(sr: f64, ratio: f64, l0: u64, frames: u64) -> Vec<WarpAnchor> {
    let lead = (LEAD_S * sr) as u64;
    let out_of = |frames: u64| (frames as f64 / ratio).round() as u64;
    vec![
        WarpAnchor::new(0, (l0 - lead) as f64),
        WarpAnchor::new(out_of(lead), l0 as f64),
        WarpAnchor::new(out_of(lead + frames), (l0 + frames) as f64),
    ]
}

/// Writes `audio` to `$DJ_LOOP_WAV_DIR/<name>.wav` when that is set, for listening
/// (`docs/listening-checklist.md`).
fn keep(name: &str, audio: &dj_engine::Rendered) {
    if let Some(dir) = std::env::var_os("DJ_LOOP_WAV_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        dj_engine::write_wav(&dir.join(format!("{name}.wav")), audio).unwrap();
    }
}

fn mono(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect()
}

/// Onset envelope: the energy of the first difference (which weights attacks over the bass),
/// over 1 ms. A stretcher may shift a tone's phase without moving its beat; this follows the
/// beat.
fn attacks(x: &[f32], sr: f64) -> Vec<f32> {
    let w = (0.001 * sr) as usize;
    let d: Vec<f32> = std::iter::once(0.0)
        .chain(x.windows(2).map(|p| (p[1] - p[0]).powi(2)))
        .collect();
    let mut out = vec![0.0f32; d.len()];
    let mut acc = 0.0f32;
    for i in 0..d.len() {
        acc += d[i];
        if i >= w {
            acc -= d[i - w];
        }
        out[i] = acc;
    }
    out
}

/// S17 at each jump: at the middle of its crossfade, which ends on the jump.
fn seams(cfg: &EngineConfig, x: &[f32], jumps: &[u64], ratio: f64) -> Vec<f32> {
    let sr = f64::from(cfg.sample_rate_hz);
    let half = cfg.stretch.jump_crossfade_ms / 1e3 * sr / 2.0 / ratio;
    jumps
        .iter()
        .map(|&j| seam_rise_db(x, cfg.sample_rate_hz, (j - half.round() as u64) as usize).unwrap())
        .collect()
}

/// Lag of `x` against `y` (samples, within ±`max`) that maximizes their normalized
/// correlation over `len` samples from `x0` and `y0`.
fn lag(x: &[f32], x0: usize, y: &[f32], y0: usize, len: usize, max: i64) -> i64 {
    let c = |d: i64| -> f64 {
        let from = (x0 as i64 + d) as usize;
        let (mut xy, mut xx) = (0.0f64, 0.0f64);
        for i in 0..len {
            let (a, b) = (f64::from(x[from + i]), f64::from(y[y0 + i]));
            xy += a * b;
            xx += a * a;
        }
        xy / xx.sqrt().max(1e-30)
    };
    (-max..=max).max_by(|&a, &b| c(a).total_cmp(&c(b))).unwrap()
}

#[test]
fn sixteen_passes_of_four_beats_hold_s17_and_land_the_next_beat() {
    let f = fixture();
    let sr_u = f.cfg.sample_rate_hz;
    let sr = f64::from(sr_u);
    let gate = Gates::default().seam_rise_db;
    let l0 = f.beats[f.first];
    let len = f.beats[f.first + 4] - l0;
    for (label, ratio, bound_ms) in [("native", 1.0, 1.0), ("stretched 1.04", 1.04, 3.0)] {
        let tail = 8 * len;
        let (anchors, jumps, after) = looped(sr, ratio, l0, &[len; 16], tail);
        assert_eq!(jumps.len(), 15);
        let t = timeline(f.id, sr_u, anchors);
        let frames = t.clips[0].warp.span().unwrap().1 as usize;
        let a = render(&f.cfg, &f.media, t.clone(), Vec::new(), frames).unwrap();
        let b = render(&f.cfg, &f.media, t, Vec::new(), frames).unwrap();
        assert_eq!(a, b, "{label}: two renders differ");
        keep(&format!("loop-16x4-{}", label.replace(' ', "-")), &a);
        let x = mono(&a.left, &a.right);
        let rises = seams(&f.cfg, &x, &jumps, ratio);
        let worst = rises.iter().copied().fold(f32::MIN, f32::max);
        println!(
            "{label}: S17 at {} seams: worst {worst:+.2} dB (gate {gate} dB)",
            rises.len()
        );
        assert!(worst <= gate, "{label}: {rises:?}");

        // The beat after the last pass, against an unlooped clip playing the same beat.
        let plain = timeline(f.id, sr_u, unlooped(sr, ratio, l0, len + tail));
        let pf = plain.clips[0].warp.span().unwrap().1 as usize;
        let p = render(&f.cfg, &f.media, plain, Vec::new(), pf).unwrap();
        let y = mono(&p.left, &p.right);
        let there = ((LEAD_S * sr + len as f64) / ratio).round() as usize;
        let window = (0.2 * sr) as usize;
        // Windows from 50 ms before each of the four beats after the last pass, so each
        // attack is inside whatever the lag; the first is the ticket's measure.
        let pre = (0.05 * sr) as usize;
        let (ex, ey) = (attacks(&x, sr), attacks(&y, sr));
        let beat_out = len as f64 / 4.0 / ratio;
        let ms: Vec<f64> = (0..4)
            .map(|k| {
                let o = (k as f64 * beat_out).round() as usize;
                let d = lag(
                    &ex,
                    after as usize + o - pre,
                    &ey,
                    there + o - pre,
                    window,
                    (0.01 * sr) as i64,
                );
                d as f64 / sr * 1e3
            })
            .collect();
        println!(
            "{label}: the beat after the last pass is {:+.3} ms from the unlooped clip's \
             (the next three: {:+.3}, {:+.3}, {:+.3} ms)",
            ms[0], ms[1], ms[2], ms[3]
        );
        for m in &ms {
            assert!(m.abs() <= bound_ms, "{label}: {ms:?} ms");
        }
        if ratio == 1.0 {
            // Natively the material after the loop is the same samples.
            let diff = (0..window)
                .map(|i| (x[after as usize + i] - y[there + i]).abs())
                .fold(0.0f32, f32::max);
            println!("{label}: largest sample difference after the loop {diff:e}");
            assert_eq!(diff, 0.0);
        }
    }
}

#[test]
fn a_roll_of_four_two_one_and_half_a_beat_holds_s17() {
    let f = fixture();
    let sr_u = f.cfg.sample_rate_hz;
    let sr = f64::from(sr_u);
    let gate = Gates::default().seam_rise_db;
    let l0 = f.beats[f.first];
    let beat = (f.beats[f.first + 4] - l0) / 4;
    // One bar of each: 4 beats once, 2 beats twice, 1 beat four times, ½ beat eight times.
    let mut lens = vec![4 * beat];
    lens.extend([2 * beat; 2]);
    lens.extend([beat; 4]);
    lens.extend([beat / 2; 8]);
    for (label, ratio) in [("native", 1.0), ("stretched 1.04", 1.04)] {
        let (anchors, jumps, _) = looped(sr, ratio, l0, &lens, 8 * beat);
        let t = timeline(f.id, sr_u, anchors);
        let frames = t.clips[0].warp.span().unwrap().1 as usize;
        let a = render(&f.cfg, &f.media, t, Vec::new(), frames).unwrap();
        keep(&format!("roll-{}", label.replace(' ', "-")), &a);
        let x = mono(&a.left, &a.right);
        let rises = seams(&f.cfg, &x, &jumps, ratio);
        let worst = rises.iter().copied().fold(f32::MIN, f32::max);
        println!(
            "roll {label}: S17 at {} seams: worst {worst:+.2} dB (gate {gate} dB)",
            rises.len()
        );
        assert_eq!(rises.len(), 14);
        assert!(worst <= gate, "roll {label}: {rises:?}");
    }
}

/// The audit measures S17 itself: a transition whose outgoing song rolls into the incoming
/// one, scored by [`dj_audit::score_transition`].
#[test]
fn the_audit_measures_s17_at_the_seams_of_a_transition() {
    use dj_core::transition::TemplateKind;
    use dj_planner::PlacedTransition;
    use std::collections::HashMap;

    let f = fixture();
    let sr_u = f.cfg.sample_rate_hz;
    let sr = f64::from(sr_u);
    let l0 = f.beats[f.first];
    let beat = (f.beats[f.first + 4] - l0) / 4;
    let lens = [4 * beat, 2 * beat, 2 * beat, beat, beat, beat, beat];
    let (anchors, jumps, after) = looped(sr, 1.0, l0, &lens, 2 * beat);
    let a = Clip {
        deck: 0,
        media: MediaRef {
            track_id: f.id,
            path: None,
        },
        trim_db: 0.0,
        warp: WarpMap { anchors },
        lanes: DeckLanes::default(),
        sources: None,
    };
    // The same song again on the other deck, from a later bar, entering at the roll's end.
    let enter = after;
    let b0 = f.beats[f.first + 32];
    let b = Clip {
        deck: 1,
        warp: WarpMap {
            anchors: vec![
                WarpAnchor::new(enter, b0 as f64),
                WarpAnchor::new(enter + 30 * sr_u as u64, (b0 + 30 * sr_u as u64) as f64),
            ],
        },
        ..a.clone()
    };
    let mut t = timeline(f.id, sr_u, Vec::new());
    t.clips = vec![a, b];
    let placed = PlacedTransition {
        template: TemplateKind::CutOnOne,
        from: f.id,
        to: f.id,
        start_s: (jumps[0] as f64 / sr) - 1.0,
        pivot_s: enter as f64 / sr,
        outgoing_end_s: (after + 2 * beat) as f64 / sr,
        end_s: (after + 2 * beat) as f64 / sr,
        predicted: None,
        predicted_bass_clash_beats: None,
        declares: TemplateKind::CutOnOne.declarations(),
        clips: vec![
            (0, dj_core::transition::ClipRole::Outgoing),
            (1, dj_core::transition::ClipRole::Incoming),
        ],
    };
    let media = &f.media;
    let mut load = |id: TrackId| -> Result<std::sync::Arc<TrackBuffer>, dj_engine::EngineError> {
        Ok(media.get(&id).unwrap().clone())
    };
    let config = dj_core::config::Config {
        engine: f.cfg.clone(),
        ..dj_core::config::Config::default()
    };
    let measured =
        dj_audit::score_transition(&config, &t, &placed, &HashMap::new(), &mut load).unwrap();
    let s17 = measured.scorecard.seam_rise_db;
    println!("audit: S17 over {} seams {s17:?} dB", jumps.len());
    assert!(
        s17.is_some_and(|v| v <= Gates::default().seam_rise_db),
        "{s17:?}"
    );
}
