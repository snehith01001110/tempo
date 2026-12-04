//! A live rig for session tests: synthetic tracks (analysis and matching audio), the live
//! renderer and a mock device clock.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use dj_core::analysis::{
    AnalysisProvenance, AudioBounds, Beat, BeatGrid, Cue, CueKind, GridSegment, Loudness, Section,
    SectionRole, Tempo, TrackAnalysis, TrackTags,
};
use dj_core::config::Config;
use dj_core::ids::{Digest, TrackId};
use dj_core::music::{Key, KeyEstimate, Mode, PitchClass};
use dj_engine::{
    AudioOutput, Controller, MediaLibrary, MockOutput, Renderer, TrackBuffer, live, prepare,
};
use dj_planner::{PlanTrack, Planner};
use dj_server::{Ack, Command, CommandKind, Session};

pub(crate) const SR: u32 = 48_000;

pub(crate) fn id(name: &str) -> TrackId {
    TrackId(Digest::of_bytes(name.as_bytes()))
}

/// A club track: 16-bar intro, 32-bar body, 16-bar outro, in `tonic` minor.
pub(crate) fn track(name: &str, bpm: f64, tonic: i32, energy: f32) -> (PlanTrack, TrackBuffer) {
    let period = 60.0 / bpm;
    let bars = [16u32, 16, 16, 16];
    let total: u32 = bars.iter().sum();
    let beats_n = total * 4;
    let offset = 0.05;
    let beats: Vec<Beat> = (0..beats_n)
        .map(|k| Beat {
            time_s: offset + f64::from(k) * period,
            bar: (k / 4) as i32 + 1,
            beat_in_bar: (k % 4) as u8 + 1,
            weight: 1.0,
        })
        .collect();
    let bar_t = |bar: u32| offset + f64::from((bar - 1) * 4) * period;
    let end_s = offset + f64::from(beats_n) * period;
    let roles = [
        SectionRole::Intro,
        SectionRole::Low,
        SectionRole::High,
        SectionRole::Outro,
    ];
    let mut sections = Vec::new();
    let mut start = 1u32;
    for (n, role) in bars.iter().zip(roles) {
        sections.push(Section {
            start_bar: start as i32,
            bars: *n,
            start_s: bar_t(start),
            end_s: bar_t(start + n).min(end_s),
            role,
            energy: if matches!(role, SectionRole::High) {
                0.9
            } else {
                0.4
            },
            has_beat: true,
            has_bass: true,
            vocal_activity: None,
            boundary_strength: 0.8,
            label: None,
        });
        start += n;
    }
    let mut cues = Vec::new();
    for (bar, kind, score) in [
        (1, CueKind::MixIn, 0.8),
        (9, CueKind::MixIn, 0.6),
        (49, CueKind::MixOut, 0.8),
        (57, CueKind::MixOut, 0.6),
    ] {
        let section = sections
            .iter()
            .position(|s| s.start_bar <= bar && bar < s.start_bar + s.bars as i32)
            .unwrap();
        cues.push(Cue {
            kind,
            bar,
            time_s: bar_t(bar as u32),
            section: section as u32,
            has_beat: true,
            has_bass: true,
            energy: 0.4,
            score,
        });
    }
    let track_id = id(name);
    let analysis = TrackAnalysis {
        track_id,
        provenance: AnalysisProvenance {
            analyzer_version: 2,
            config_fingerprint: Digest::of_bytes(b"synthetic"),
            decoder: "synthetic".into(),
            beat_tracker: "synthetic".into(),
            key_detector: "synthetic".into(),
        },
        source_sample_rate_hz: SR,
        source_channels: 2,
        duration_s: end_s + 0.5,
        bounds: AudioBounds {
            start_s: offset,
            end_s,
        },
        loudness: Loudness {
            integrated_lufs: -14.0,
            true_peak_dbtp: -3.0,
            short_term_lufs: Vec::new(),
            short_term_hop_s: 0.5,
            momentary_lufs: Vec::new(),
            momentary_hop_s: 0.1,
            block_lufs: Vec::new(),
        },
        grid: Some(BeatGrid {
            segments: vec![GridSegment {
                first_beat: 0,
                last_beat: beats_n - 1,
                bpm,
                rms_residual_ms: 0.3,
                constant_tempo: true,
            }],
            beats,
            tempo: Tempo { bpm, alt_bpm: None },
            beats_per_bar: 4,
            grid_stability: 0.95,
            meter_confidence: 0.9,
        }),
        key: KeyEstimate {
            key: Some(Key::new(PitchClass::wrapping(tonic), Mode::Minor)),
            confidence: 0.8,
            tonalness: 0.6,
            harmonic_ratio: 0.5,
            margin: 0.0,
        },
        sections,
        cues,
        energy,
        tags: TrackTags::default(),
        mix_map: None,
        repetition: None,
        events: Vec::new(),
        hook: None,
        beat_notes: Vec::new(),
        title_words: Vec::new(),
        character: None,
    };
    // Audio: a pad on the key's tonic, a click and a low kick on every beat.
    let frames = ((end_s + 0.5) * f64::from(SR)) as usize;
    let pad_hz = 110.0 * 2f64.powf(f64::from(tonic.rem_euclid(12)) / 12.0) * 2.0;
    let mut left = vec![0.0f32; frames];
    for (i, v) in left.iter_mut().enumerate() {
        let t = i as f64 / f64::from(SR);
        *v = (0.12 * (2.0 * std::f64::consts::PI * pad_hz * t).sin()) as f32;
    }
    let kick = (0.08 * f64::from(SR)) as usize;
    for k in 0..beats_n {
        let at = ((offset + f64::from(k) * period) * f64::from(SR)) as usize;
        for j in 0..kick.min(frames.saturating_sub(at)) {
            let x = j as f64 / f64::from(SR);
            let env = (-x * 40.0).exp();
            left[at + j] += (0.35 * env * (2.0 * std::f64::consts::PI * 55.0 * x).sin()) as f32;
        }
    }
    // Loudness measured from the audio itself (EBU R128), as analysis does.
    let mut analysis = analysis;
    analysis.loudness = measure_loudness(&left, analysis.loudness.short_term_hop_s);
    let audio = TrackBuffer {
        right: left.clone(),
        left,
    };
    (
        PlanTrack {
            has_stems: false,
            vocal_lines: None,
            id: track_id,
            duration_s: analysis.duration_s,
            analysis: Some(Arc::new(analysis)),
        },
        audio,
    )
}

/// Integrated, short-term (every `hop_s`) and momentary (every 0.1 s) loudness of mono audio
/// played on both channels.
fn measure_loudness(x: &[f32], hop_s: f64) -> Loudness {
    let mode = ebur128::Mode::M | ebur128::Mode::S | ebur128::Mode::I;
    let mut m = ebur128::EbuR128::new(2, SR, mode).unwrap();
    let step = (0.1 * f64::from(SR)) as usize;
    let per_short = (hop_s / 0.1).round() as usize;
    let lufs = |v: f64| if v.is_finite() { v as f32 } else { -70.0 };
    let (mut short_term_lufs, mut momentary_lufs) = (Vec::new(), Vec::new());
    for (k, chunk) in x.chunks(step).enumerate() {
        m.add_frames_planar_f32(&[chunk, chunk]).unwrap();
        momentary_lufs.push(lufs(m.loudness_momentary().unwrap_or(f64::NEG_INFINITY)));
        if (k + 1) % per_short.max(1) == 0 {
            short_term_lufs.push(lufs(m.loudness_shortterm().unwrap_or(f64::NEG_INFINITY)));
        }
    }
    Loudness {
        integrated_lufs: m.loudness_global().unwrap_or(-14.0),
        true_peak_dbtp: -3.0,
        short_term_lufs,
        short_term_hop_s: hop_s,
        momentary_lufs,
        momentary_hop_s: 0.1,
        block_lufs: Vec::new(),
    }
}

/// Eight tracks within sync range and neighbouring keys, plus two far tempos.
pub(crate) fn library() -> Vec<(PlanTrack, TrackBuffer)> {
    let specs: [(&str, f64, i32, f32); 10] = [
        ("a", 124.0, 9, 0.4),
        ("b", 125.0, 4, 0.5),
        ("c", 126.0, 11, 0.6),
        ("d", 123.0, 2, 0.5),
        ("e", 127.0, 9, 0.8),
        ("f", 124.0, 4, 0.7),
        ("g", 128.0, 6, 0.9),
        ("h", 122.0, 7, 0.6),
        ("i", 100.0, 9, 0.5),
        ("j", 140.0, 4, 0.7),
    ];
    specs
        .iter()
        .map(|&(n, b, k, e)| track(n, b, k, e))
        .collect()
}

/// Session + live engine + mock device, everything loaded.
pub(crate) struct Rig {
    pub(crate) cfg: Config,
    pub(crate) session: Session,
    pub(crate) ctl: Controller,
    pub(crate) renderer: Renderer,
    pub(crate) device: MockOutput,
    pub(crate) media: MediaLibrary,
    /// Left channel of everything the device played.
    pub(crate) played: Vec<f32>,
    pub(crate) max_quiet: u64,
    pub(crate) seq: u64,
    pub(crate) capture: bool,
    /// When stretcher resyncs happened: (seconds, revision playing).
    pub(crate) resyncs: Vec<(f64, u64)>,
}

impl Rig {
    pub(crate) fn new() -> Self {
        Self::with(|planner, cfg| Session::new(planner, cfg, Some(id("a"))).unwrap())
    }

    /// A rig whose session is made by `make` from the standard library's planner.
    pub(crate) fn with(make: impl FnOnce(Planner, &Config) -> Session) -> Self {
        Self::with_library(library(), make)
    }

    /// A rig on the given tracks, whose session is made by `make`.
    pub(crate) fn with_library(
        lib: Vec<(PlanTrack, TrackBuffer)>,
        make: impl FnOnce(Planner, &Config) -> Session,
    ) -> Self {
        let cfg = Config::default();
        let mut media = MediaLibrary::new();
        let mut tracks = Vec::new();
        for (t, audio) in lib {
            media.insert(t.id, audio);
            tracks.push(t);
        }
        let planner = Planner::new(tracks, &cfg);
        let session = make(planner, &cfg);
        let (ctl, renderer, source) = live(&cfg.engine);
        let mut device = MockOutput::new(SR, 512);
        device.start(Box::new(source)).unwrap();
        let mut rig = Self {
            cfg,
            session,
            ctl,
            renderer,
            device,
            media,
            played: Vec::new(),
            max_quiet: 0,
            seq: 0,
            capture: true,
            resyncs: Vec::new(),
        };
        rig.sync();
        rig
    }

    /// Output position the session sees.
    pub(crate) fn now(&self) -> u64 {
        self.ctl.status().rendered
    }

    /// One control-loop iteration: session update, timeline send, janitor.
    pub(crate) fn sync(&mut self) {
        let status = self.ctl.status();
        if let Some(t) = self.session.update(status.rendered, status.quiet_samples) {
            let prepared = prepare(&self.cfg.engine, t, &self.media).unwrap();
            self.ctl.send(prepared).unwrap();
        }
        self.ctl.collect();
    }

    /// Runs the virtual clock for `seconds`, with a control-loop iteration every callback.
    pub(crate) fn run(&mut self, seconds: f64) {
        let callbacks =
            (seconds * f64::from(SR) / self.device.buffer_frames() as f64).ceil() as usize;
        for _ in 0..callbacks {
            self.sync();
            self.renderer.pump();
            let out = self.device.callback();
            if self.capture {
                self.played.extend(out.iter().step_by(2));
            }
            let st = self.ctl.status();
            if st.resyncs as usize > self.resyncs.len() {
                self.resyncs
                    .push((st.rendered as f64 / f64::from(SR), st.revision));
            }
            let quiet = self.ctl.status().quiet_samples;
            // Ignore the start of the set (before the first audio reaches the device).
            if self.ctl.status().played > u64::from(SR) {
                self.max_quiet = self.max_quiet.max(quiet);
            }
        }
    }

    pub(crate) fn command(&mut self, kind: CommandKind) -> Ack {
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
