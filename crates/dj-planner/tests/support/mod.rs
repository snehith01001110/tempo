//! Synthetic analyses for planner tests: DJ-style tracks with exact grids and structure.
#![allow(dead_code, clippy::unwrap_used)]

use std::sync::Arc;

use dj_core::analysis::{
    AnalysisProvenance, AudioBounds, Beat, BeatGrid, Cue, CueKind, Ending, GridSegment, IntroKind,
    Loudness, MixMap, MixPoint, Section, SectionRole, Tempo, TrackAnalysis, TrackTags,
};
use dj_core::config::Config;
use dj_core::ids::{Digest, TrackId};
use dj_core::music::{Key, KeyEstimate, Mode, PitchClass};
use dj_core::timeline::Timeline;
use dj_core::transition::TransitionSpec;
use dj_planner::PlanTrack;

/// Parameters of a synthetic track.
#[derive(Clone, Debug)]
pub(crate) struct Synth {
    pub(crate) name: String,
    pub(crate) bpm: f64,
    /// `(tonic, minor)`, or `None` for an atonal track.
    pub(crate) key: Option<(i32, bool)>,
    pub(crate) key_confidence: f32,
    pub(crate) energy: f32,
    pub(crate) intro_bars: u32,
    pub(crate) body_bars: u32,
    pub(crate) outro_bars: u32,
    pub(crate) beatless_intro: bool,
    pub(crate) grid_stability: f32,
    pub(crate) meter_confidence: f32,
    pub(crate) artist: Option<String>,
    /// Leading silence before the first beat, in seconds.
    pub(crate) offset_s: f64,
    /// Title tag (its words link songs, TX-11).
    pub(crate) title: Option<String>,
    /// Year tag.
    pub(crate) year: Option<i32>,
}

impl Synth {
    pub(crate) fn club(name: &str, bpm: f64, tonic: i32, minor: bool, energy: f32) -> Self {
        Self {
            name: name.to_owned(),
            bpm,
            key: Some((tonic, minor)),
            key_confidence: 0.8,
            energy,
            intro_bars: 16,
            body_bars: 48,
            outro_bars: 16,
            beatless_intro: false,
            grid_stability: 0.95,
            meter_confidence: 0.9,
            artist: None,
            offset_s: 0.05,
            title: None,
            year: None,
        }
    }
}

pub(crate) fn id(name: &str) -> TrackId {
    TrackId(Digest::of_bytes(name.as_bytes()))
}

/// The analysis the synthetic track would get.
pub(crate) fn analysis(s: &Synth) -> TrackAnalysis {
    let period = 60.0 / s.bpm;
    let bars = s.intro_bars + s.body_bars + s.outro_bars;
    let beats_total = bars * 4;
    let beats: Vec<Beat> = (0..beats_total)
        .map(|k| Beat {
            time_s: s.offset_s + f64::from(k) * period,
            bar: (k / 4) as i32 + 1,
            beat_in_bar: (k % 4) as u8 + 1,
            weight: if s.beatless_intro && k < s.intro_bars * 4 {
                0.0
            } else {
                1.0
            },
        })
        .collect();
    let bar_time = |bar: u32| s.offset_s + f64::from((bar - 1) * 4) * period;
    let end_s = s.offset_s + f64::from(beats_total) * period;
    let mut sections = Vec::new();
    let mut start_bar = 1u32;
    let parts = [
        (
            s.intro_bars,
            SectionRole::Intro,
            0.3,
            !s.beatless_intro,
            false,
        ),
        (s.body_bars / 2, SectionRole::Low, 0.6, true, true),
        (
            s.body_bars - s.body_bars / 2,
            SectionRole::High,
            0.95,
            true,
            true,
        ),
        (s.outro_bars, SectionRole::Outro, 0.3, true, false),
    ];
    for (n, role, energy, has_beat, has_bass) in parts {
        if n == 0 {
            continue;
        }
        sections.push(Section {
            start_bar: start_bar as i32,
            bars: n,
            start_s: bar_time(start_bar),
            end_s: bar_time(start_bar + n).min(end_s),
            role,
            energy,
            has_beat,
            has_bass,
            vocal_activity: None,
            boundary_strength: 0.8,
            label: None,
        });
        start_bar += n;
    }
    // Cues: phrase starts in the first and last 30 %.
    let mut cues = Vec::new();
    for (i, sec) in sections.iter().enumerate() {
        let mut off = 0;
        while off < sec.bars {
            let bar = sec.start_bar as u32 + off;
            let t = bar_time(bar);
            let pos = (t - s.offset_s) / (end_s - s.offset_s);
            let cue = |kind, score| Cue {
                kind,
                bar: bar as i32,
                time_s: t,
                section: i as u32,
                has_beat: sec.has_beat,
                has_bass: sec.has_bass,
                energy: sec.energy,
                score,
            };
            if pos <= 0.3 {
                let score = if sec.role == SectionRole::Intro {
                    0.8
                } else {
                    0.5
                } - pos as f32;
                cues.push(cue(CueKind::MixIn, score));
            }
            if pos >= 0.7 {
                let score = if sec.role == SectionRole::Outro {
                    0.8
                } else {
                    0.5
                } + pos as f32 / 10.0;
                cues.push(cue(CueKind::MixOut, score));
            }
            off += 8;
        }
    }
    let key = s.key.map(|(tonic, minor)| {
        Key::new(
            PitchClass::wrapping(tonic),
            if minor { Mode::Minor } else { Mode::Major },
        )
    });
    let level: Vec<f32> = {
        let hop = 0.1;
        let n = ((end_s + 0.5) / hop).ceil() as usize;
        (0..n)
            .map(|k| {
                let t = k as f64 * hop;
                sections
                    .iter()
                    .find(|sec| sec.start_s <= t && t < sec.end_s)
                    .map_or(-70.0, |sec| -18.0 + 10.0 * sec.energy)
            })
            .collect()
    };
    TrackAnalysis {
        track_id: id(&s.name),
        provenance: AnalysisProvenance {
            analyzer_version: 1,
            config_fingerprint: Digest::of_bytes(b"synthetic"),
            decoder: "synthetic".into(),
            beat_tracker: "synthetic".into(),
            key_detector: "synthetic".into(),
        },
        source_sample_rate_hz: 48_000,
        source_channels: 2,
        duration_s: end_s + 0.5,
        bounds: AudioBounds {
            start_s: s.offset_s,
            end_s,
        },
        loudness: Loudness {
            integrated_lufs: -10.0 - f64::from(s.energy) * 2.0,
            true_peak_dbtp: -0.5,
            // Louder sections are louder: the level follows each section's energy, silence
            // outside the audible span.
            short_term_lufs: level.clone(),
            short_term_hop_s: 0.1,
            momentary_lufs: level,
            momentary_hop_s: 0.1,
            block_lufs: Vec::new(),
        },
        grid: Some(BeatGrid {
            segments: vec![GridSegment {
                first_beat: 0,
                last_beat: beats_total - 1,
                bpm: s.bpm,
                rms_residual_ms: 0.5,
                constant_tempo: true,
            }],
            beats,
            tempo: Tempo {
                bpm: s.bpm,
                alt_bpm: None,
            },
            beats_per_bar: 4,
            grid_stability: s.grid_stability,
            meter_confidence: s.meter_confidence,
        }),
        key: KeyEstimate {
            key,
            confidence: if key.is_some() { s.key_confidence } else { 0.0 },
            tonalness: 0.5,
            harmonic_ratio: 0.5,
            margin: 0.0,
        },
        sections,
        cues,
        energy: s.energy,
        tags: TrackTags {
            artist: s.artist.clone(),
            title: s.title.clone(),
            year: s.year,
            ..TrackTags::default()
        },
        mix_map: None,
        repetition: None,
        events: Vec::new(),
        hook: None,
        beat_notes: Vec::new(),
        title_words: s
            .title
            .as_deref()
            .map(dj_core::words::title_words)
            .unwrap_or_default(),
        character: None,
    }
}

/// Gives a synthetic analysis a mix map (AN-01) as the analysis would make it: each beat at its
/// section's level, a point every 4 bars of each section (half phrases 4 bars into each
/// 8-bar phrase), drums where the section has a beat, something pitched outside the intro.
pub(crate) fn with_mix_map(a: &mut TrackAnalysis) {
    let grid = a.grid.as_ref().unwrap();
    let level_at = |t: f64| {
        a.sections
            .iter()
            .find(|s| s.start_s <= t && t < s.end_s)
            .map_or(-70.0, |s| -18.0 + 10.0 * s.energy)
    };
    let mut levels: Vec<f32> = a.loudness.short_term_lufs.clone();
    levels.retain(|l| *l > -69.5);
    levels.sort_by(f32::total_cmp);
    let body = levels[((levels.len() - 1) as f64 * 0.7).round() as usize];
    let beat_lufs: Vec<f32> = grid.beats.iter().map(|b| level_at(b.time_s)).collect();
    let section_of = |t: f64| {
        a.sections
            .iter()
            .position(|s| s.start_s <= t && t < s.end_s)
    };
    let bar_s = 4.0 * 60.0 / grid.tempo.bpm;
    let mean = |t0: f64, t1: f64| {
        let v: Vec<f32> = grid
            .beats
            .iter()
            .zip(&beat_lufs)
            .filter(|(b, _)| b.time_s >= t0 && b.time_s < t1)
            .map(|(_, l)| *l)
            .collect();
        if v.is_empty() {
            -70.0
        } else {
            v.iter().sum::<f32>() / v.len() as f32
        }
    };
    let beat_bass_db: Vec<f32> = grid
        .beats
        .iter()
        .map(|b| match section_of(b.time_s) {
            Some(i) if a.sections[i].has_bass => 0.0,
            _ => -20.0,
        })
        .collect();
    let mut points = Vec::new();
    for (i, s) in a.sections.iter().enumerate() {
        let mut off = 0;
        while off < s.bars {
            let bar = s.start_bar + off as i32;
            let t = s.start_s + f64::from(off) * bar_s;
            let after = section_of(t + 0.01).map(|k| &a.sections[k]);
            let before = section_of(t - 0.01).map(|k| &a.sections[k]);
            points.push(MixPoint {
                bar,
                time_s: t,
                section: i as u32,
                section_start: off == 0,
                before_lu: mean(t - 2.0 * bar_s, t) - body,
                after_lu: mean(t, t + 4.0 * bar_s) - body,
                drums_before: before.is_some_and(|x| x.has_beat),
                drums_after: after.is_some_and(|x| x.has_beat),
                pitched_after: after.is_some_and(|x| x.role != SectionRole::Intro),
                low_after_db: if after.is_some_and(|x| x.has_bass) {
                    0.0
                } else {
                    -20.0
                },
                in_fade_out: false,
                half_phrase: off % 8 == 4,
                vocal: None,
            });
            off += 4;
        }
    }
    let beatless = a.sections.first().is_some_and(|s| !s.has_beat);
    a.mix_map = Some(MixMap {
        body_lufs: body,
        beat_lufs,
        beat_bass_db,
        beat_band_lufs: Vec::new(),
        intro: if beatless {
            IntroKind::Beatless
        } else {
            IntroKind::DrumsOnly
        },
        drums_start_s: None,
        ending: Ending::Cold,
        points,
    });
}

pub(crate) fn plan_track(s: &Synth) -> PlanTrack {
    let a = analysis(s);
    let (id, duration_s) = (a.track_id, a.duration_s);
    PlanTrack::new(id, Some(Arc::new(a)), duration_s)
}

pub(crate) fn config() -> Config {
    Config::default()
}

/// Phrase starts of a synthetic analysis: section starts and every 8 bars inside sections.
pub(crate) fn phrase_starts(a: &TrackAnalysis) -> Vec<i32> {
    let mut out = Vec::new();
    for s in &a.sections {
        let mut off = 0;
        while off < s.bars {
            out.push(s.start_bar + off as i32);
            off += 8;
        }
    }
    out
}

/// Every warp segment's playback ratio.
pub(crate) fn ratios(t: &Timeline) -> Vec<f64> {
    t.clips
        .iter()
        .flat_map(|c| {
            c.warp.anchors.windows(2).map(|w| {
                (w[1].source_frame - w[0].source_frame)
                    / (w[1].output_sample - w[0].output_sample) as f64
            })
        })
        .collect()
}

/// Whether a transition is beat-synced.
pub(crate) fn is_synced(spec: &TransitionSpec) -> bool {
    spec.template.is_synced()
}
