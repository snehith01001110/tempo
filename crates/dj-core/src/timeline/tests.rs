use proptest::prelude::*;

use super::*;
use crate::ids::Digest;

const SR: u32 = 48_000;
/// One beat at 125 BPM, 48 kHz.
const BEAT: u64 = 23_040;

fn track(name: &str) -> TrackId {
    TrackId(Digest::of_bytes(name.as_bytes()))
}

fn pt(at: u64, value: f32, shape: CurveShape) -> LanePoint {
    LanePoint { at, value, shape }
}

fn lane(points: Vec<LanePoint>) -> Option<AutomationLane> {
    Some(AutomationLane { points })
}

fn anchor(output_sample: u64, source_frame: f64) -> WarpAnchor {
    WarpAnchor {
        output_sample,
        source_frame,
        jump_to: None,
    }
}

/// A 32-beat blend with a bass swap: A plays natively; B enters at beat 32 time-stretched from
/// 123 to 125 BPM with its lows killed, the lows swap at beat 48, A fades out by beat 64.
fn example_blend() -> Timeline {
    use CurveShape::*;
    let ratio_b = 125.0 / 123.0;
    let b_start = 32 * BEAT;
    let b_anchors = (0..=12)
        .map(|i| {
            let out = b_start + i * 8 * BEAT;
            anchor(out, 24_000.0 + (i * 8 * BEAT) as f64 * ratio_b)
        })
        .collect();
    Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: SR,
        revision: 1,
        start_sample: 0,
        clips: vec![
            Clip {
                deck: 0,
                media: MediaRef {
                    track_id: track("example track A"),
                    path: Some("fixtures/out/house_124_a_minor.wav".to_owned()),
                },
                trim_db: -2.5,
                warp: WarpMap {
                    anchors: vec![anchor(0, 0.0), anchor(64 * BEAT, (64 * BEAT) as f64)],
                },
                lanes: DeckLanes {
                    gain: lane(vec![
                        pt(56 * BEAT, 1.0, EqualPower),
                        pt(64 * BEAT, 0.0, Hold),
                    ]),
                    eq_low: lane(vec![pt(48 * BEAT, 1.0, Linear), pt(49 * BEAT, 0.0, Hold)]),
                    ..DeckLanes::default()
                },
                sources: None,
            },
            Clip {
                deck: 1,
                media: MediaRef {
                    track_id: track("example track B"),
                    path: None,
                },
                trim_db: 1.0,
                warp: WarpMap { anchors: b_anchors },
                lanes: DeckLanes {
                    gain: lane(vec![pt(b_start, 0.0, EqualPower), pt(40 * BEAT, 1.0, Hold)]),
                    eq_low: lane(vec![pt(48 * BEAT, 0.0, Linear), pt(49 * BEAT, 1.0, Hold)]),
                    hpf_hz: lane(vec![
                        pt(b_start, 400.0, Exponential),
                        pt(40 * BEAT, 20.0, Hold),
                    ]),
                    ..DeckLanes::default()
                },
                sources: None,
            },
        ],
        master: MasterLanes::default(),
    }
}

#[test]
fn example_validates_and_matches_committed_file() {
    let timeline = example_blend();
    timeline.validate(&TimelineLimits::default()).unwrap();
    let mut json = timeline.to_json().unwrap();
    json.push('\n');
    crate::golden::check("schemas/examples/timeline-blend.json", &json);
    let parsed = Timeline::from_json(&json, &TimelineLimits::default()).unwrap();
    assert_eq!(parsed, timeline);
}

/// One clip that loops a bar: 8 bars natively, then bar 8 (4 beats) four times, then a roll
/// of 2, 1 and ½ beats on its last beat, then on from bar 9 at the output time an unlooped
/// clip would reach it 4 bars and 3½ beats later (ADR 0025).
fn example_loop() -> Timeline {
    let bar = 4 * BEAT;
    let src = |beats: u64| (beats * BEAT) as f64;
    let mut anchors = vec![anchor(0, 0.0)];
    let mut out = 8 * bar;
    // Four passes of bar 8: the first three end with a jump back to its start.
    for _ in 0..3 {
        anchors.push(WarpAnchor::jump(out + bar, src(36), src(32)));
        out += bar;
    }
    out += bar;
    // A roll on the last beat of bar 8: 2, 1 and ½ beats, each a loop of the one before.
    for half_beats in [4u64, 2, 1] {
        let len = half_beats * BEAT / 2;
        anchors.push(WarpAnchor::jump(out, src(36), src(36) - len as f64));
        out += len;
    }
    anchors.push(anchor(out + 4 * bar, src(36) + (4 * bar) as f64));
    Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: SR,
        revision: 1,
        start_sample: 0,
        clips: vec![Clip {
            deck: 0,
            media: MediaRef {
                track_id: track("example track A"),
                path: Some("fixtures/out/house_124_a_minor.wav".to_owned()),
            },
            trim_db: -2.5,
            warp: WarpMap { anchors },
            lanes: DeckLanes::default(),
            sources: None,
        }],
        master: MasterLanes::default(),
    }
}

#[test]
fn loop_example_validates_and_matches_committed_file() {
    let timeline = example_loop();
    timeline.validate(&TimelineLimits::default()).unwrap();
    let mut json = timeline.to_json().unwrap();
    json.push('\n');
    crate::golden::check("schemas/examples/timeline-loop.json", &json);
    let parsed = Timeline::from_json(&json, &TimelineLimits::default()).unwrap();
    assert_eq!(parsed, timeline);
}

/// Song A's vocal alone on deck 2, echoed out over its own instrumental on deck 3 (both at
/// A's own tempo), while B plays on deck 1 (EN-02, ADR 0025).
fn example_acapella() -> Timeline {
    let mut t = example_blend();
    let a = t.clips[0].clone();
    t.clips[0].deck = 2;
    t.clips[0].sources = Some(vec![Stem::Vocals]);
    t.clips[0].lanes = DeckLanes {
        echo_send: lane(vec![
            pt(48 * BEAT, 0.0, CurveShape::Linear),
            pt(56 * BEAT, 0.8, CurveShape::Hold),
        ]),
        echo_feedback: lane(vec![pt(0, 0.6, CurveShape::Hold)]),
        echo_delay_samples: lane(vec![pt(0, (3 * BEAT) as f32, CurveShape::Hold)]),
        gain: lane(vec![
            pt(56 * BEAT, 1.0, CurveShape::Linear),
            pt(64 * BEAT, 0.0, CurveShape::Hold),
        ]),
        ..DeckLanes::default()
    };
    t.clips.push(Clip {
        deck: 3,
        sources: Some(vec![Stem::Drums, Stem::Bass, Stem::Other]),
        ..a
    });
    t
}

#[test]
fn acapella_example_validates_and_matches_committed_file() {
    let timeline = example_acapella();
    timeline.validate(&TimelineLimits::default()).unwrap();
    let mut json = timeline.to_json().unwrap();
    json.push('\n');
    crate::golden::check("schemas/examples/timeline-acapella.json", &json);
    let parsed = Timeline::from_json(&json, &TimelineLimits::default()).unwrap();
    assert_eq!(parsed, timeline);
    assert!(timeline.clips[0].is_split() && !timeline.clips[0].plays(Stem::Drums));
    assert!(!timeline.clips[1].is_split() && timeline.clips[1].plays(Stem::Vocals));
}

#[test]
fn the_same_track_on_two_decks() {
    let ok = |t: &Timeline| t.validate(&TimelineLimits::default());
    let mut t = example_acapella();
    // Overlapping stems over the same part of the track: refused.
    t.clips[2].sources = Some(vec![Stem::Drums, Stem::Vocals]);
    assert!(matches!(
        ok(&t),
        Err(TimelineError::SameTrackTwice {
            first: 0,
            second: 2
        })
    ));
    // The whole track twice at once: refused.
    t.clips[0].sources = None;
    t.clips[2].sources = None;
    assert!(matches!(ok(&t), Err(TimelineError::SameTrackTwice { .. })));
    // ... unless the two play different parts of it (a tease of a later hook).
    let len = 64 * BEAT;
    for a in &mut t.clips[2].warp.anchors {
        a.source_frame += (len + BEAT) as f64;
    }
    ok(&t).unwrap();
    // Or one after the other on two decks.
    let mut t = example_acapella();
    t.clips[2].lanes = DeckLanes::default();
    for a in &mut t.clips[2].warp.anchors {
        a.output_sample += len + 1;
    }
    ok(&t).unwrap();
    // A split song stretched or pitched: refused.
    let mut t = example_acapella();
    t.clips[2].warp.anchors[1].source_frame *= 1.02;
    assert!(matches!(
        ok(&t),
        Err(TimelineError::SplitStretched { clip: 2 })
    ));
    let mut t = example_acapella();
    t.clips[0].lanes.pitch_semitones = lane(vec![pt(0, 1.0, CurveShape::Hold)]);
    assert!(matches!(
        ok(&t),
        Err(TimelineError::SplitStretched { clip: 0 })
    ));
    // Sources must name something, and each stem once.
    expect_err(|t| t.clips[0].sources = Some(Vec::new()), "names no stem");
    expect_err(
        |t| t.clips[0].sources = Some(vec![Stem::Bass, Stem::Bass]),
        "names a stem twice",
    );
}

#[test]
fn a_jump_moves_the_source_and_played_frames_count_on() {
    let warp = WarpMap {
        anchors: vec![
            anchor(0, 1_000.0),
            WarpAnchor::jump(4_000, 5_000.0, 1_000.0),
            WarpAnchor::jump(8_000, 5_000.0, 3_000.0),
            anchor(10_000, 5_000.0),
        ],
    };
    assert_eq!(warp.jumps().count(), 2);
    assert_eq!(warp.source_at(3_999), Some(4_999.0));
    assert_eq!(warp.source_at(4_000), Some(1_000.0));
    assert_eq!(warp.source_at(8_000), Some(3_000.0));
    assert_eq!(warp.ratio_at(9_000), Some(1.0));
    assert_eq!(warp.played_at(3_999), Some(4_999.0));
    assert_eq!(warp.played_at(4_000), Some(5_000.0));
    assert_eq!(warp.played_at(8_000), Some(9_000.0));
    assert_eq!(warp.played_at(10_000), Some(11_000.0));
    // Without jumps the played position is the source position.
    let plain = &example_blend().clips[1].warp;
    for t in [32 * BEAT, 40 * BEAT + 17, 96 * BEAT] {
        assert_eq!(plain.played_at(t), plain.source_at(t));
    }
}

#[test]
fn jumps_are_checked() {
    let limits = TimelineLimits::default();
    let check = |anchors: Vec<WarpAnchor>| {
        let mut t = example_loop();
        t.clips[0].warp.anchors = anchors;
        t.validate(&limits).map_err(|e| e.to_string())
    };
    let s = |ms: u64| ms * u64::from(SR) / 1_000;
    // A loop of 100 ms, played twice.
    assert!(
        check(vec![
            anchor(0, 0.0),
            WarpAnchor::jump(s(100), s(100) as f64, 0.0),
            anchor(s(200), s(100) as f64),
        ])
        .is_ok()
    );
    let err = |anchors, want: &str| {
        let e = check(anchors).unwrap_err();
        assert!(e.contains(want), "expected `{want}` in `{e}`");
    };
    err(
        vec![
            WarpAnchor::jump(0, 0.0, 10.0),
            anchor(s(100), s(100) as f64),
        ],
        "first and last",
    );
    err(
        vec![anchor(0, 0.0), WarpAnchor::jump(s(100), s(100) as f64, 0.0)],
        "first and last",
    );
    err(
        vec![
            anchor(0, 0.0),
            WarpAnchor::jump(s(100), s(100) as f64, f64::NAN),
            anchor(s(200), s(100) as f64),
        ],
        "jump_to must be finite",
    );
    // Too soon after the start, and too soon after another jump.
    err(
        vec![
            anchor(0, 0.0),
            WarpAnchor::jump(s(10), s(10) as f64, 0.0),
            anchor(s(200), s(190) as f64),
        ],
        "less than 20 ms",
    );
    err(
        vec![
            anchor(0, 0.0),
            WarpAnchor::jump(s(100), s(100) as f64, 0.0),
            WarpAnchor::jump(s(110), s(10) as f64, 0.0),
            anchor(s(200), s(90) as f64),
        ],
        "less than 20 ms",
    );
    // The segment after a jump still moves forward within the ratio limits.
    err(
        vec![
            anchor(0, 0.0),
            WarpAnchor::jump(s(100), s(100) as f64, s(300) as f64),
            anchor(s(200), s(250) as f64),
        ],
        "strictly increase",
    );
    err(
        vec![
            anchor(0, 0.0),
            WarpAnchor::jump(s(100), s(100) as f64, 0.0),
            anchor(s(200), s(300) as f64),
        ],
        "playback ratio",
    );
    // A bounded number of jumps per clip.
    let mut many = vec![anchor(0, 0.0)];
    for k in 1..=129u64 {
        many.push(WarpAnchor::jump(k * s(50), s(50) as f64, 0.0));
    }
    many.push(anchor(130 * s(50), s(50) as f64));
    err(many, "more than 128 jumps");
}

#[test]
fn committed_schema_is_current() {
    let schema = schemars::schema_for!(Timeline);
    let mut json = serde_json::to_string_pretty(&schema).unwrap();
    json.push('\n');
    crate::golden::check("schemas/timeline.schema.json", &json);
}

#[test]
fn curve_endpoints_are_exact() {
    for shape in [
        CurveShape::Linear,
        CurveShape::EqualPower,
        CurveShape::Exponential,
    ] {
        for (v0, v1) in [(0.25f32, 1.0f32), (1.0, 0.25), (20.0, 400.0)] {
            assert_eq!(shape.interpolate(v0, v1, 0.0), v0, "{shape:?}");
            assert!(
                (shape.interpolate(v0, v1, 1.0) - v1).abs() <= v1 * 1e-6,
                "{shape:?}"
            );
        }
    }
}

#[test]
fn equal_power_crossfade_has_constant_power() {
    for i in 0..=100 {
        let x = f64::from(i) / 100.0;
        let fade_in = f64::from(CurveShape::EqualPower.interpolate(0.0, 1.0, x));
        let fade_out = f64::from(CurveShape::EqualPower.interpolate(1.0, 0.0, x));
        assert!(
            (fade_in * fade_in + fade_out * fade_out - 1.0).abs() < 1e-6,
            "x={x}"
        );
    }
}

#[test]
fn exponential_midpoint_is_geometric_mean() {
    let mid = CurveShape::Exponential.interpolate(100.0, 10_000.0, 0.5);
    assert!((mid - 1_000.0).abs() < 0.01, "{mid}");
}

#[test]
fn hold_keeps_value_until_the_next_point() {
    assert_eq!(CurveShape::Hold.interpolate(1.0, 0.0, 0.999), 1.0);
    let lane = AutomationLane {
        points: vec![
            pt(100, 1.0, CurveShape::Hold),
            pt(200, 0.0, CurveShape::Hold),
        ],
    };
    assert_eq!(lane.value_at(199), Some(1.0));
    assert_eq!(lane.value_at(200), Some(0.0));
}

#[test]
fn lane_holds_outside_its_points() {
    let lane = AutomationLane {
        points: vec![
            pt(100, 0.5, CurveShape::Linear),
            pt(200, 1.0, CurveShape::Linear),
        ],
    };
    assert_eq!(lane.value_at(0), Some(0.5));
    assert_eq!(lane.value_at(150), Some(0.75));
    assert_eq!(lane.value_at(10_000), Some(1.0));
    assert_eq!(AutomationLane { points: vec![] }.value_at(5), None);
}

#[test]
fn warp_interpolates_linearly_and_is_silent_outside() {
    let warp = WarpMap {
        anchors: vec![
            anchor(1_000, 0.0),
            anchor(2_000, 1_100.0),
            anchor(3_000, 2_100.0),
        ],
    };
    assert_eq!(warp.source_at(999), None);
    assert_eq!(warp.source_at(1_000), Some(0.0));
    assert_eq!(warp.source_at(1_500), Some(550.0));
    assert_eq!(warp.ratio_at(1_500), Some(1.1));
    assert_eq!(warp.source_at(2_000), Some(1_100.0));
    assert_eq!(warp.ratio_at(2_500), Some(1.0));
    assert_eq!(warp.source_at(3_000), Some(2_100.0));
    assert_eq!(warp.source_at(3_001), None);
}

fn expect_err(mutate: impl FnOnce(&mut Timeline), want: &str) {
    let mut t = example_blend();
    mutate(&mut t);
    let err = t
        .validate(&TimelineLimits::default())
        .unwrap_err()
        .to_string();
    assert!(err.contains(want), "expected `{want}` in `{err}`");
}

#[test]
fn rejects_malformed_timelines() {
    expect_err(|t| t.schema_version = 2, "schema version 2");
    expect_err(|t| t.sample_rate_hz = 0, "sample_rate_hz");
    expect_err(|t| t.clips[1].deck = 4, "deck 4 is outside");
    expect_err(|t| t.clips[0].trim_db = f32::NAN, "trim_db");
    expect_err(
        |t| t.clips[0].warp.anchors.truncate(1),
        "at least two anchors",
    );
    expect_err(
        |t| t.clips[0].warp.anchors[1].source_frame = 0.0,
        "strictly increase",
    );
    expect_err(
        |t| t.clips[0].warp.anchors[1].source_frame = (64 * BEAT) as f64 * 3.0,
        "playback ratio",
    );
    expect_err(|t| t.clips[1].deck = 0, "overlap on deck 0");
    expect_err(
        |t| t.clips[0].lanes.gain.as_mut().unwrap().points[0].value = 5.0,
        "outside [0, 4]",
    );
    expect_err(
        |t| t.clips[0].lanes.gain.as_mut().unwrap().points[1].at = 56 * BEAT,
        "strictly increase in `at`",
    );
    expect_err(
        |t| t.clips[1].lanes.hpf_hz.as_mut().unwrap().points[0].value = 0.5,
        "outside [1, 24000]",
    );
    expect_err(
        |t| {
            t.clips[0].lanes.eq_mid = lane(vec![
                pt(0, 0.0, CurveShape::Exponential),
                pt(BEAT, 1.0, CurveShape::Hold),
            ]);
        },
        "positive values",
    );
    expect_err(
        |t| t.clips[0].lanes.echo_send = Some(AutomationLane::constant(0.5)),
        "requires lane `echo_delay_samples`",
    );
    expect_err(
        |t| {
            // Deck 1 reused for a later clip: the earlier clip's lanes must end before it starts.
            let mut later = t.clips[1].clone();
            let shift = 200 * BEAT;
            for a in &mut later.warp.anchors {
                a.output_sample += shift;
            }
            later.lanes = DeckLanes::default();
            t.clips[1].lanes.gain = lane(vec![
                pt(32 * BEAT, 0.0, CurveShape::Linear),
                pt(300 * BEAT, 1.0, CurveShape::Hold),
            ]);
            t.clips.push(later);
        },
        "outside the clip's deck ownership",
    );
}

#[test]
fn effect_lanes_are_checked() {
    for lane in ["echo_hold", "echo_return"] {
        expect_err(
            |t| {
                let l = Some(AutomationLane::constant(0.5));
                if lane == "echo_hold" {
                    t.clips[0].lanes.echo_hold = l;
                } else {
                    t.clips[0].lanes.echo_return = l;
                }
            },
            &format!("lane `{lane}` requires lane `echo_delay_samples`"),
        );
    }
    expect_err(
        |t| t.clips[0].lanes.reverb_send = Some(AutomationLane::constant(1.5)),
        "outside [0, 1]",
    );
    expect_err(
        |t| t.master.riser_level = Some(AutomationLane::constant(0.1)),
        "lane `riser_level` requires lane `riser_hz`",
    );
    expect_err(
        |t| {
            t.master.riser_level = Some(AutomationLane::constant(0.5));
            t.master.riser_hz = Some(AutomationLane::constant(1_000.0));
        },
        "outside [0, 0.32]",
    );
    let end = |t: &Timeline| t.clips[0].warp.span().unwrap().1;
    let brake = |at: u64| {
        lane(vec![
            pt(at, 1.0, CurveShape::Linear),
            pt(at + BEAT, 0.0, CurveShape::Hold),
        ])
    };
    // A brake over the clip's last beat is fine.
    let mut t = example_blend();
    t.clips[0].lanes.varispeed = brake(end(&t) - BEAT);
    t.validate(&TimelineLimits::default()).unwrap();
    expect_err(
        |t| t.clips[0].lanes.varispeed = brake(end(t)),
        "outside the clip's span",
    );
    expect_err(
        |t| {
            t.clips[0].lanes.varispeed = lane(vec![pt(end(t) - BEAT, -5.0, CurveShape::Hold)]);
        },
        "outside [-4, 4]",
    );
    expect_err(
        |t| {
            let start = t.clips[0].warp.span().unwrap().0;
            t.clips[0].lanes.varispeed = brake(start);
        },
        "longer than 30000 ms",
    );
    let mut t = example_loop();
    let jump = t.clips[0].warp.jumps().last().unwrap().output_sample;
    t.clips[0].lanes.varispeed = brake(jump);
    let err = t.validate(&TimelineLimits::default()).unwrap_err();
    assert!(err.to_string().contains("a jump at or after"), "{err}");
}

#[test]
fn rejects_unknown_json_fields() {
    let mut json: serde_json::Value = serde_json::to_value(example_blend()).unwrap();
    json["clips"][0]["lanes"]["eq_lo"] = serde_json::json!({ "points": [] });
    let err = Timeline::from_json(&json.to_string(), &TimelineLimits::default()).unwrap_err();
    assert!(matches!(err, TimelineError::Json(_)), "{err}");
}

// ---------------------------------------------------------------------------------------------
// Property test: any valid timeline survives a JSON round trip exactly.

fn arb_shape() -> impl Strategy<Value = CurveShape> {
    prop_oneof![
        Just(CurveShape::Linear),
        Just(CurveShape::EqualPower),
        Just(CurveShape::Exponential),
        Just(CurveShape::Hold),
    ]
}

fn arb_warp() -> impl Strategy<Value = WarpMap> {
    (
        0u64..10_000_000,
        0.0f64..1.0e7,
        prop::collection::vec((1u64..200_000, 0.6f64..1.9, 0u8..8), 1..40),
    )
        .prop_map(|(start_out, start_src, steps)| {
            let mut anchors = vec![anchor(start_out, start_src)];
            let (mut out, mut src) = (start_out, start_src);
            let mut since = start_out;
            for (step, ratio, jump) in steps {
                let next_src = src + step as f64 * ratio;
                // Guard against float rounding pushing the slope out of bounds.
                let slope = (next_src - src) / step as f64;
                if !(0.5..=2.0).contains(&slope) || next_src <= src {
                    continue;
                }
                out += step;
                src = next_src;
                // One anchor in eight jumps back (20 ms at 96 kHz apart at least).
                if jump == 0 && out - since >= 1_920 {
                    let to = src * 0.5;
                    anchors.push(WarpAnchor::jump(out, src, to));
                    src = to;
                    since = out;
                } else {
                    anchors.push(anchor(out, src));
                }
            }
            if anchors.len() < 2 || anchors.last().is_some_and(WarpAnchor::is_jump) {
                anchors.push(anchor(out + 1, src + 1.0));
            }
            WarpMap { anchors }
        })
}

/// A lane for `param` with points inside `[start, start + len)`.
fn arb_lane(
    param: LaneParam,
    sample_rate_hz: u32,
    start: u64,
    len: u64,
) -> impl Strategy<Value = AutomationLane> {
    let (lo, hi) = param.range(sample_rate_hz);
    prop::collection::vec((0u64..len.max(1), lo..=hi, arb_shape()), 1..16).prop_map(
        move |mut raw| {
            raw.sort_by_key(|(at, _, _)| *at);
            raw.dedup_by_key(|(at, _, _)| *at);
            let mut points: Vec<LanePoint> = raw
                .into_iter()
                .map(|(off, value, shape)| pt(start + off, value, shape))
                .collect();
            for i in 0..points.len().saturating_sub(1) {
                let (v0, v1) = (points[i].value, points[i + 1].value);
                if points[i].shape == CurveShape::Exponential && !(v0 > 0.0 && v1 > 0.0) {
                    points[i].shape = CurveShape::Linear;
                }
            }
            AutomationLane { points }
        },
    )
}

fn arb_clip(deck: u8, sr: u32) -> impl Strategy<Value = Clip> {
    (arb_warp(), any::<[u8; 32]>(), -60.0f32..24.0, any::<bool>()).prop_flat_map(
        move |(warp, id, trim_db, with_path)| {
            let (start, end) = warp.span().unwrap_or((0, 1));
            let len = end - start + 48_000; // lanes may run past the warp (echo tails)
            let opt = |param| prop::option::of(arb_lane(param, sr, start, len));
            (
                (
                    opt(LaneParam::Gain),
                    opt(LaneParam::EqLow),
                    opt(LaneParam::EqMid),
                    opt(LaneParam::EqHigh),
                    opt(LaneParam::HpfHz),
                    opt(LaneParam::LpfHz),
                ),
                (
                    opt(LaneParam::FilterQ),
                    prop::option::of((
                        arb_lane(LaneParam::EchoSend, sr, start, len),
                        arb_lane(LaneParam::EchoDelaySamples, sr, start, len),
                    )),
                    opt(LaneParam::EchoFeedback),
                    opt(LaneParam::PitchSemitones),
                    opt(LaneParam::StemGain(Stem::Vocals)),
                ),
                (
                    opt(LaneParam::ReverbSend),
                    opt(LaneParam::EchoHold),
                    opt(LaneParam::EchoReturn),
                ),
            )
                .prop_map(move |(a, b, c)| {
                    let (gain, eq_low, eq_mid, eq_high, hpf_hz, lpf_hz) = a;
                    let (filter_q, echo, echo_feedback, pitch_semitones, vocals) = b;
                    let (echo_send, echo_delay_samples) = match echo {
                        Some((s, d)) => (Some(s), Some(d)),
                        None => (None, None),
                    };
                    let (reverb_send, hold, ret) = c;
                    // Hold and return need the delay lane, as the send does.
                    let echo_on = echo_delay_samples.is_some();
                    let (echo_hold, echo_return) = if echo_on { (hold, ret) } else { (None, None) };
                    Clip {
                        deck,
                        media: MediaRef {
                            track_id: TrackId(Digest::from_bytes(id)),
                            path: with_path.then(|| format!("tracks/{deck}.mp3")),
                        },
                        trim_db,
                        warp: warp.clone(),
                        lanes: DeckLanes {
                            gain,
                            eq_low,
                            eq_mid,
                            eq_high,
                            hpf_hz,
                            lpf_hz,
                            filter_q,
                            echo_send,
                            echo_feedback,
                            echo_delay_samples,
                            pitch_semitones,
                            echo_hold,
                            echo_return,
                            reverb_send,
                            varispeed: None,
                            stems: vocals.map(|v| StemLanes {
                                vocals: Some(v),
                                ..StemLanes::default()
                            }),
                        },
                        sources: None,
                    }
                })
        },
    )
}

fn arb_timeline() -> impl Strategy<Value = Timeline> {
    prop::sample::select(vec![44_100u32, 48_000, 96_000]).prop_flat_map(|sr| {
        (
            any::<u64>(),
            0u64..1_000_000,
            (1usize..=4).prop_flat_map(move |n| {
                (0..n)
                    .map(|deck| arb_clip(deck as u8, sr))
                    .collect::<Vec<_>>()
            }),
            prop::option::of(arb_lane(LaneParam::MasterGain, sr, 0, 1_000_000)),
            prop::option::of((
                arb_lane(LaneParam::RiserLevel, sr, 0, 1_000_000),
                arb_lane(LaneParam::RiserHz, sr, 0, 1_000_000),
            )),
        )
            .prop_map(
                move |(revision, start_sample, clips, master, riser)| Timeline {
                    schema_version: TIMELINE_SCHEMA_VERSION,
                    sample_rate_hz: sr,
                    revision,
                    start_sample,
                    clips,
                    master: MasterLanes {
                        gain: master,
                        riser_level: riser.as_ref().map(|r| r.0.clone()),
                        riser_hz: riser.map(|r| r.1),
                    },
                },
            )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn json_round_trip_is_exact(t in arb_timeline()) {
        let limits = TimelineLimits::default();
        t.validate(&limits).unwrap();
        let json = t.to_json().unwrap();
        let back = Timeline::from_json(&json, &limits).unwrap();
        prop_assert_eq!(&back, &t);
        prop_assert_eq!(back.to_json().unwrap(), json);
    }

    #[test]
    fn warp_played_position_is_monotone(warp in arb_warp(), probes in prop::collection::vec(any::<u64>(), 2..50)) {
        let (start, end) = warp.span().unwrap();
        let mut ts: Vec<u64> = probes.into_iter().map(|p| start + p % (end - start + 1)).collect();
        ts.sort_unstable();
        let sources: Vec<f64> = ts.iter().map(|&t| warp.played_at(t).unwrap()).collect();
        for pair in sources.windows(2) {
            prop_assert!(pair[1] >= pair[0]);
        }
    }
}
