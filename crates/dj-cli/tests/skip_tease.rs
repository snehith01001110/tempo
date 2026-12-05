//! TX-12, for TX-08's tease: a skip pressed while a tease plays. A tease commits its whole
//! transition from the tease's start (ADR 0052), so the skip lands inside a running
//! transition: the session shortens it, the tease fades over a quarter of a second, and the
//! teased song still arrives once, as itself. The session's invariants hold, the set plays on
//! without a gap or an xrun, and the transition the skip left meets every gate.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::collections::HashMap;
use std::sync::Arc;

use dj_analysis::Analyzer;
use dj_core::config::{BeatTrackerChoice, Config};
use dj_core::decode::DecodedAudio;
use dj_core::ids::{Digest, TrackId};
use dj_core::transition::{ClipRole, TemplateKind};
use dj_engine::{
    AudioOutput, Controller, EngineError, MediaLibrary, MockOutput, Renderer, TrackBuffer, live,
    prepare,
};
use dj_fixtures::FixtureSpec;
use dj_planner::{PlanTrack, Planner};
use dj_server::{Ack, Command, CommandKind, Session};

struct Song {
    track: PlanTrack,
    audio: Arc<TrackBuffer>,
    lines: Vec<(f64, f64)>,
}

fn config() -> Config {
    let mut config = Config::default();
    config.analysis.beat_tracker = BeatTrackerChoice::Dsp;
    config.analysis.stems.system_activity = false;
    config
}

/// `name` about `seconds` long, renamed `as_name`, with another seed, at `bpm` when given.
fn long(name: &str, as_name: &str, seed: u64, bpm: Option<f64>) -> FixtureSpec {
    let mut spec = dj_fixtures::find(name).unwrap().at_length(240.0);
    spec.name = as_name.to_owned();
    spec.seed = seed;
    if let Some(bpm) = bpm {
        spec.tempo.start_bpm = bpm;
        spec.key = dj_fixtures::find("pop_hook_first_118").unwrap().key;
    }
    spec
}

/// Without its voice: the hook bars are unsung, so a tease needs no stems.
fn unsung(mut spec: FixtureSpec) -> FixtureSpec {
    for section in &mut spec.sections {
        section.vocal = dj_fixtures::Vocal::None;
    }
    spec
}

fn song(spec: &FixtureSpec, config: &Config) -> Song {
    let r = dj_fixtures::render(spec);
    let id = TrackId(Digest::of_bytes(spec.name.as_bytes()));
    let decoded = DecodedAudio {
        sample_rate_hz: r.truth.sample_rate_hz,
        channels: vec![r.left.clone(), r.right.clone()],
        gapless_trimmed: true,
        codec: "pcm".to_owned(),
    };
    let mut analyzer = Analyzer::new(config.analysis.clone(), None);
    let (analysis, _) = analyzer
        .analyze_decoded(&decoded, Default::default(), id, "fixture")
        .unwrap();
    let lines: Vec<(f64, f64)> = r
        .truth
        .vocal_lines
        .iter()
        .map(|l| (l.start_s, l.end_s))
        .collect();
    Song {
        audio: Arc::new(TrackBuffer::from_decoded(&decoded, config.engine.sample_rate_hz).unwrap()),
        track: {
            let mut t = PlanTrack::new(
                id,
                Some(Arc::new(analysis)),
                r.left.len() as f64 / f64::from(r.truth.sample_rate_hz),
            );
            t.vocal_lines = Some(lines.clone().into());
            t
        },
        lines,
    }
}

/// The largest step between consecutive samples.
fn max_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// Session, live engine and mock device on a virtual clock.
struct Rig {
    config: Config,
    session: Session,
    ctl: Controller,
    renderer: Renderer,
    device: MockOutput,
    media: MediaLibrary,
    played: Vec<f32>,
    max_quiet: u64,
    seq: u64,
}

impl Rig {
    fn sec(&self, n: u64) -> f64 {
        n as f64 / f64::from(self.config.engine.sample_rate_hz)
    }

    fn now(&self) -> u64 {
        self.ctl.status().rendered
    }

    fn sync(&mut self) {
        let status = self.ctl.status();
        if let Some(t) = self.session.update(status.rendered, status.quiet_samples) {
            let prepared = prepare(&self.config.engine, t, &self.media).unwrap();
            self.ctl.send(prepared).unwrap();
        }
        self.ctl.collect();
    }

    fn run(&mut self, seconds: f64) {
        let sr = f64::from(self.config.engine.sample_rate_hz);
        let callbacks = (seconds * sr / self.device.buffer_frames() as f64).ceil() as usize;
        for _ in 0..callbacks {
            self.sync();
            self.renderer.pump();
            let out = self.device.callback();
            self.played.extend(out.iter().step_by(2));
            let st = self.ctl.status();
            if st.played as f64 > sr {
                self.max_quiet = self.max_quiet.max(st.quiet_samples);
            }
        }
    }

    fn command(&mut self, kind: CommandKind) -> Ack {
        self.seq += 1;
        let now = self.now();
        let ack = self.session.command(
            Command {
                caller: "test".into(),
                request_id: format!("r{}", self.seq),
                idempotency_key: Some(format!("k{}", self.seq)),
                kind,
            },
            now,
        );
        self.sync();
        ack
    }
}

#[test]
fn a_skip_while_a_tease_plays_keeps_the_invariants_and_the_gates() {
    let config = config();
    assert!(config.engine.decks >= 4, "a tease needs a deck of its own");
    let songs = [
        song(
            &long("house_124_am", "house_a_118", 7, Some(118.0)),
            &config,
        ),
        song(
            &unsung(long("pop_hook_first_118", "pop_b_118", 105, None)),
            &config,
        ),
        song(
            &long("house_124_am", "house_c_118", 11, Some(118.0)),
            &config,
        ),
    ];
    let (a, b) = (songs[0].track.id, songs[1].track.id);
    let sr = config.engine.sample_rate_hz;
    let mut media = MediaLibrary::new();
    for s in &songs {
        media.insert_shared(s.track.id, Arc::clone(&s.audio));
    }
    let planner = Planner::new(songs.iter().map(|s| s.track.clone()).collect(), &config);
    let session = Session::new(planner, &config, Some(a)).unwrap();
    let (ctl, renderer, source) = live(&config.engine);
    let mut device = MockOutput::new(sr, 512);
    device.start(Box::new(source)).unwrap();
    let mut rig = Rig {
        config: config.clone(),
        session,
        ctl,
        renderer,
        device,
        media,
        played: Vec::new(),
        max_quiet: 0,
        seq: 0,
    };
    rig.sync();
    rig.run(2.0);
    assert!(rig.command(CommandKind::PlayNext(b)).accepted);
    let ack = rig.command(CommandKind::Technique(TemplateKind::TeaseRecall));
    assert!(ack.accepted, "{ack:?}");
    let k = rig
        .session
        .compiled()
        .transitions
        .iter()
        .position(|t| t.to == b)
        .unwrap();
    let placed = rig.session.compiled().transitions[k].clone();
    assert_eq!(
        placed.template,
        TemplateKind::TeaseRecall,
        "no tease planned"
    );
    let span = |rig: &Rig, role: ClipRole| {
        rig.session
            .compiled()
            .transition_clips(k)
            .iter()
            .find(|c| c.1 == role)
            .map(|c| {
                let (s, e) = c.0.warp.span().unwrap();
                (rig.sec(s), rig.sec(e))
            })
    };
    let (t0, t1) = span(&rig, ClipRole::Tease).unwrap();
    let (entry, _) = span(&rig, ClipRole::Incoming).unwrap();
    println!(
        "tease {t0:.2} to {t1:.2} s, entry at {entry:.2} s, pivot {:.2} s, A out at {:.2} s",
        placed.pivot_s, placed.outgoing_end_s
    );

    // Into the tease: B's hook plays under A.
    let press = (t0 + t1) / 2.0;
    rig.run(press - rig.sec(rig.now()));
    let now = rig.now();
    assert!(
        rig.session.status(now).transition.is_some(),
        "the tease is part of its transition"
    );
    let ack = rig.command(CommandKind::Skip);
    println!("skip at {:.2} s: {}", rig.sec(now), ack.message);
    assert!(ack.accepted, "{ack:?}");
    rig.session.check().unwrap();
    let after = rig.session.compiled().transitions[k].clone();
    assert_eq!(after.to, b, "the teased song is still the one that arrives");
    assert!(
        after.outgoing_end_s < placed.outgoing_end_s - 1.0,
        "the skip did not shorten the transition: A out at {:.2} s, was {:.2} s",
        after.outgoing_end_s,
        placed.outgoing_end_s
    );
    // The tease leaves over a quarter of a second from the skip; B then arrives once, as
    // itself, after the tease (the set's clips: one per song, and the tease).
    let (u0, u1) = span(&rig, ClipRole::Tease).unwrap();
    let (entry_after, _) = span(&rig, ClipRole::Incoming).unwrap();
    println!(
        "after: tease {u0:.2} to {u1:.2} s, entry at {entry_after:.2} s, A out at {:.2} s",
        after.outgoing_end_s
    );
    assert!((u0 - t0).abs() < 1e-6);
    assert!(u1 <= rig.sec(now) + 1.0, "the tease plays on to {u1:.2} s");
    assert!(u1 < entry_after, "the tease overlaps the song's entry");
    let b_clips: Vec<(f64, f64)> = rig
        .session
        .compiled()
        .timeline
        .clips
        .iter()
        .filter(|c| c.media.track_id == b)
        .map(|c| {
            let (s, e) = c.warp.span().unwrap();
            (rig.sec(s), rig.sec(e))
        })
        .collect();
    println!("B's clips: {b_clips:?}");
    // Before the set comes back to B (a later step may play it again), B is heard twice:
    // the tease, then the song itself from its entry.
    let early: Vec<&(f64, f64)> = b_clips.iter().filter(|c| c.0 < after.end_s).collect();
    assert_eq!(
        early.len(),
        2,
        "B plays as its tease and as itself, nothing more"
    );

    // The set plays on: B arrives, no gap, no xrun, nothing jumps.
    rig.run(after.end_s - rig.sec(now) + 4.0);
    let status = rig.session.status(rig.now());
    assert_eq!(status.current, b);
    assert_eq!(status.errors, 0);
    assert_eq!(rig.ctl.status().xruns, 0);
    assert!(
        rig.max_quiet < u64::from(sr),
        "silence of {} samples",
        rig.max_quiet
    );
    // The tease leaves without a click: no step in the second after the skip larger than
    // the music's own in the two before it (fixture audio has sharp hits of its own).
    let at = now as usize;
    let sr_n = sr as usize;
    let before = max_step(&rig.played[at - 2 * sr_n..at]);
    let after_skip = max_step(&rig.played[at..at + sr_n]);
    println!("largest sample step: {before:.4} before the skip, {after_skip:.4} after it");
    assert!(after_skip <= before * 1.05, "{after_skip} > {before}");
    rig.session.check().unwrap();

    // The transition the skip left, measured as the audit measures a set.
    let mut plan = rig.session.plan().clone();
    plan.steps.truncate(k + 1);
    let compiled = dj_planner::compile(rig.session.planner(), &plan, &config).unwrap();
    let analyses = songs
        .iter()
        .map(|s| (s.track.id, s.track.analysis().unwrap()))
        .collect();
    let names: HashMap<TrackId, String> = songs
        .iter()
        .enumerate()
        .map(|(i, s)| (s.track.id, format!("song {i}")))
        .collect();
    let held: HashMap<TrackId, Arc<TrackBuffer>> = songs
        .iter()
        .map(|s| (s.track.id, Arc::clone(&s.audio)))
        .collect();
    let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
        held.get(&id)
            .cloned()
            .ok_or_else(|| EngineError::Load(format!("{id}")))
    };
    let extras = dj_audit::AuditExtras {
        specs: plan.steps.iter().map(|s| s.transition.clone()).collect(),
        vocal_lines: songs
            .iter()
            .map(|s| (s.track.id, s.lines.clone()))
            .collect(),
        ..Default::default()
    };
    let audit = dj_audit::audit(
        &config, &compiled, &analyses, &names, &mut load, None, &extras,
    )
    .unwrap();
    let t = &audit.transitions[k];
    println!(
        "the skipped tease: hole {:.2} LU, jump {:.2} dB, beat {:?} ms, failures {:?}",
        t.scorecard.hole_lu, t.scorecard.jump_db, t.scorecard.beat_worst_ms, t.scorecard.failures
    );
    assert!(
        t.scorecard.failures.is_empty(),
        "{:?}",
        t.scorecard.failures
    );
}
