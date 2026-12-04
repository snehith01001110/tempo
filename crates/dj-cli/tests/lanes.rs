//! The lanes nobody wrote (M10 EN-04): each of the planner's helpers in `dj_planner::lanes`
//! writes a lane whose value reaches the engine's parameter (measured in the rendered audio),
//! and gain staging keeps a four-deck passage off the limiter.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::collections::HashMap;
use std::sync::Arc;

use dj_audit::meter::STEP_S;
use dj_audit::{LIMITER_HOLD_DB, LIMITER_HOLD_MAX_S, Meter, limiter_hold_s};
use dj_core::config::{Config, EngineConfig};
use dj_core::decode::DecodedAudio;
use dj_core::ids::{Digest, TrackId};
use dj_core::timeline::{
    Clip, CurveShape, DeckLanes, MasterLanes, MediaRef, TIMELINE_SCHEMA_VERSION, Timeline,
    WarpAnchor, WarpMap,
};
use dj_engine::{
    EngineError, MediaLibrary, RenderRange, TrackBuffer, render, render_range_metered,
};
use dj_planner::lanes::{self, Band};

const SR: u32 = 48_000;

fn id(name: &str) -> TrackId {
    TrackId(Digest::of_bytes(name.as_bytes()))
}

fn s(seconds: f64) -> u64 {
    (seconds * f64::from(SR)) as u64
}

/// A clip of track `name` on `deck`, playing natively from output `from_s` to `to_s`.
fn clip(deck: u8, name: &str, from_s: f64, to_s: f64, lanes: DeckLanes) -> Clip {
    Clip {
        deck,
        media: MediaRef {
            track_id: id(name),
            path: None,
        },
        trim_db: 0.0,
        warp: WarpMap {
            anchors: vec![
                WarpAnchor {
                    output_sample: s(from_s),
                    source_frame: 0.0,
                    jump_to: None,
                },
                WarpAnchor {
                    output_sample: s(to_s),
                    source_frame: (to_s - from_s) * f64::from(SR),
                    jump_to: None,
                },
            ],
        },
        lanes,
        sources: None,
    }
}

fn timeline(clips: Vec<Clip>, master: MasterLanes) -> Timeline {
    Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: SR,
        revision: 1,
        start_sample: 0,
        clips,
        master,
    }
}

fn tone(hz: f64, amp: f64, seconds: f64) -> Vec<f32> {
    (0..(seconds * f64::from(SR)) as usize)
        .map(|i| (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(SR)).sin()) as f32)
        .collect()
}

/// RMS of `x[from_s..to_s]`, dB.
fn rms_db(x: &[f32], from_s: f64, to_s: f64) -> f64 {
    let part = &x[s(from_s) as usize..s(to_s) as usize];
    let p: f64 = part.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / part.len() as f64;
    10.0 * p.max(1e-20).log10()
}

/// Frequency of a steady tone in `x[from_s..to_s]`, from its upward zero crossings.
fn frequency(x: &[f32], from_s: f64, to_s: f64) -> f64 {
    let part = &x[s(from_s) as usize..s(to_s) as usize];
    let ups: Vec<usize> = (1..part.len())
        .filter(|&i| part[i - 1] < 0.0 && part[i] >= 0.0)
        .collect();
    let (first, last) = (ups[0], ups[ups.len() - 1]);
    (ups.len() - 1) as f64 * f64::from(SR) / (last - first) as f64
}

/// Renders `clips` (each playing a tone track named in `tracks`) for `seconds`, the limiter on.
fn play(tracks: &[(&str, Vec<f32>)], t: Timeline, seconds: f64) -> Vec<f32> {
    let mut media = MediaLibrary::new();
    for (name, audio) in tracks {
        media.insert(
            id(name),
            TrackBuffer {
                left: audio.clone(),
                right: audio.clone(),
            },
        );
    }
    let cfg = EngineConfig::default();
    render(&cfg, &media, t, Vec::new(), s(seconds) as usize)
        .unwrap()
        .left
}

#[test]
fn mid_and_high_eq_reach_the_isolator() {
    for (band, hz) in [(Band::Mid, 1_000.0), (Band::High, 9_000.0)] {
        let mut lanes = DeckLanes::default();
        lanes::eq(
            &mut lanes,
            band,
            (s(1.0), 1.0),
            (s(2.0), 0.0),
            CurveShape::Linear,
        );
        let out = play(
            &[("t", tone(hz, 0.25, 5.0))],
            timeline(vec![clip(0, "t", 0.0, 5.0, lanes)], MasterLanes::default()),
            5.0,
        );
        let (before, after) = (rms_db(&out, 0.2, 0.9), rms_db(&out, 2.5, 4.5));
        println!("{band:?} band, {hz} Hz: {before:.1} dB at unity, {after:.1} dB killed");
        assert!(before > -16.0, "{band:?}: the tone plays at unity");
        assert!(
            before - after > 30.0,
            "{band:?}: killed by {:.1} dB",
            before - after
        );
    }
}

#[test]
fn resonance_reaches_the_filter() {
    let mut lanes = DeckLanes::default();
    lanes::ramp(
        &mut lanes.lpf_hz,
        (0, 1_000.0),
        (0, 1_000.0),
        CurveShape::Hold,
    );
    lanes::resonance(
        &mut lanes,
        (s(1.0), std::f32::consts::FRAC_1_SQRT_2),
        (s(2.0), 6.0),
    );
    let out = play(
        &[("t", tone(1_000.0, 0.05, 5.0))],
        timeline(vec![clip(0, "t", 0.0, 5.0, lanes)], MasterLanes::default()),
        5.0,
    );
    let (flat, peaked) = (rms_db(&out, 0.2, 0.9), rms_db(&out, 2.5, 4.5));
    println!("1 kHz at a 1 kHz low-pass: Q 0.707 {flat:.1} dB, Q 6 {peaked:.1} dB");
    // At the cutoff a second-order filter's gain is Q: −3 dB at 0.707, +15.6 dB at 6.
    assert!(
        (peaked - flat - 18.6).abs() < 2.0,
        "{:.1} dB",
        peaked - flat
    );
}

#[test]
fn the_incoming_deck_echoes() {
    // The outgoing deck plays a tone; the incoming deck (deck 1) a 100 ms burst at 2 s, then
    // silence. With an echo on the incoming deck the burst repeats every 300 ms.
    let delay = 0.3;
    let mut burst = vec![0.0f32; s(6.0) as usize];
    let b = tone(2_000.0, 0.3, 0.1);
    burst[s(2.0) as usize..s(2.0) as usize + b.len()].copy_from_slice(&b);
    let run = |echo: bool| {
        let mut incoming = DeckLanes::default();
        if echo {
            lanes::echo(
                &mut incoming,
                (s(0.5), s(1.0)),
                0.8,
                0.5,
                (delay * f64::from(SR)) as f32,
            );
        }
        let t = timeline(
            vec![
                clip(0, "a", 0.0, 6.0, DeckLanes::default()),
                clip(1, "b", 0.0, 6.0, incoming),
            ],
            MasterLanes::default(),
        );
        play(
            &[("a", tone(200.0, 0.0, 6.0)), ("b", burst.clone())],
            t,
            6.0,
        )
    };
    let (dry, wet) = (run(false), run(true));
    let at = |x: &[f32], from: f64| rms_db(x, from, from + 0.1);
    println!(
        "after the burst: dry {:.1} dB, with the echo {:.1} dB (first repeat), {:.1} dB (second)",
        at(&dry, 2.0 + delay),
        at(&wet, 2.0 + delay),
        at(&wet, 2.0 + 2.0 * delay)
    );
    assert!(
        at(&dry, 2.0 + delay) < -80.0,
        "dry, nothing follows the burst"
    );
    assert!(at(&wet, 2.0 + delay) > -30.0, "the first repeat");
    assert!(
        at(&wet, 2.0 + 2.0 * delay) < at(&wet, 2.0 + delay),
        "repeats decay"
    );
}

#[test]
fn a_moving_pitch_reaches_the_stretcher() {
    let mut lanes = DeckLanes::default();
    lanes::pitch_glide(&mut lanes, (s(1.0), 0.0), (s(3.0), 12.0));
    let out = play(
        &[("t", tone(440.0, 0.25, 6.0))],
        timeline(vec![clip(0, "t", 0.0, 6.0, lanes)], MasterLanes::default()),
        6.0,
    );
    let (start, mid, end) = (
        frequency(&out, 0.3, 0.9),
        frequency(&out, 1.95, 2.05),
        frequency(&out, 4.0, 5.5),
    );
    println!("pitch: {start:.1} Hz, {mid:.1} Hz half way, {end:.1} Hz at +12");
    assert!((start - 440.0).abs() < 3.0);
    assert!(
        (mid - 622.3).abs() < 25.0,
        "half way through the glide: {mid:.1}"
    );
    assert!((end - 880.0).abs() < 6.0);
}

#[test]
fn the_master_gain_reaches_the_bus() {
    let mut master = MasterLanes::default();
    lanes::master_gain(
        &mut master,
        (s(1.0), 1.0),
        (s(2.0), 0.5),
        CurveShape::Linear,
    );
    let out = play(
        &[("t", tone(440.0, 0.25, 5.0))],
        timeline(vec![clip(0, "t", 0.0, 5.0, DeckLanes::default())], master),
        5.0,
    );
    let drop = rms_db(&out, 0.2, 0.9) - rms_db(&out, 2.5, 4.5);
    println!("master gain 0.5: {drop:.2} dB down");
    assert!((drop - 6.02).abs() < 0.1);
}

/// The 70th percentile of `values` (a song's body level, as the audit takes it).
fn body(values: &[f32]) -> f64 {
    let mut v: Vec<f32> = values.iter().copied().filter(|x| x.is_finite()).collect();
    v.sort_by(f32::total_cmp);
    f64::from(v[((v.len() - 1) as f64 * 0.7) as usize])
}

/// Four fixture songs on four decks, entering 4 s apart and all four sounding together for
/// 18 s (a double drop of two pairs), each trimmed to `target` LUFS as the engine gains them.
/// The predicted level is each song's short-term loudness, as analysis stores it. Returns the
/// longest limiter hold unstaged and staged, seconds, and the deepest gain reduction unstaged
/// and staged, dB.
fn four_decks(target: f64) -> [f64; 4] {
    let mut config = Config::default();
    config.engine.gain.target_loudness_lufs = target;
    let mut buffers: HashMap<TrackId, Arc<TrackBuffer>> = HashMap::new();
    let mut levels: HashMap<TrackId, Vec<f32>> = HashMap::new();
    let mut clips = Vec::new();
    for (k, spec) in dj_fixtures::songs().into_iter().take(4).enumerate() {
        let spec = spec.at_length(34.0);
        let rendered = dj_fixtures::render(&spec);
        let decoded = DecodedAudio {
            sample_rate_hz: spec.sample_rate_hz,
            channels: vec![rendered.left, rendered.right],
            gapless_trimmed: true,
            codec: "pcm".to_owned(),
        };
        let track = TrackBuffer::from_decoded(&decoded, SR).unwrap();
        let mut meter = Meter::new(SR, 0.0, false).unwrap();
        meter.push(&track.left, &track.right);
        let short_term = meter.finish().short_term;
        let name = format!("song{k}");
        let mut c = clip(k as u8, &name, 4.0 * k as f64, 30.0, DeckLanes::default());
        let gain = (target - body(&short_term)).min(config.engine.gain.max_track_gain_db);
        c.trim_db = gain as f32;
        levels.insert(id(&name), short_term);
        buffers.insert(id(&name), Arc::new(track));
        clips.push(c);
    }
    let level = |track: TrackId, t: f64| {
        let st = levels.get(&track)?;
        Some(f64::from(st[((t / STEP_S) as usize).min(st.len() - 1)]))
    };
    let hold = |t: &Timeline| {
        let mut load = |track: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
            Ok(buffers[&track].clone())
        };
        let mut gains = Vec::new();
        render_range_metered(
            &config.engine,
            t,
            &RenderRange::whole(s(31.0) as usize),
            &mut load,
            &mut |_: &[f32], _: &[f32]| Ok(()),
            &mut |g| gains.push(g),
        )
        .unwrap();
        let deepest = gains.iter().copied().fold(1.0f32, f32::min);
        let held = limiter_hold_s(&gains, config.engine.block_frames, SR, LIMITER_HOLD_DB);
        (held, -20.0 * deepest.log10())
    };
    let mut t = timeline(clips, MasterLanes::default());
    let (before, deepest_before) = hold(&t);
    let cut = lanes::stage_gain(&mut t, &level, &config.planner.staging);
    let (after, deepest_after) = hold(&t);
    println!(
        "four decks at {target} LUFS: the limiter held more than 3 dB for {before:.2} s \
         unstaged (deepest {deepest_before:.1} dB), {after:.2} s staged (deepest \
         {deepest_after:.1} dB; master down {cut:.1} dB at most)"
    );
    [
        before,
        after,
        f64::from(deepest_before),
        f64::from(deepest_after),
    ]
}

/// The fixtures' four-deck passage stays off the limiter at the default target, staged or
/// not (their peaks are short: the limiter lets go between them). At a louder target it still
/// holds under a second. Staging takes at least 1 dB off the deepest reduction at both.
#[test]
fn gain_staging_keeps_four_decks_off_the_limiter() {
    for target in [-14.0, -8.0] {
        let [before, after, deepest_before, deepest_after] = four_decks(target);
        assert!(
            before < LIMITER_HOLD_MAX_S,
            "{target}: {before:.2} s unstaged"
        );
        assert!(after < LIMITER_HOLD_MAX_S, "{target}: {after:.2} s staged");
        assert!(
            deepest_after < deepest_before - 1.0,
            "{target}: {deepest_before:.1} dB, {deepest_after:.1} dB staged"
        );
    }
}
