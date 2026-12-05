//! Running an audit: render the set and each of its songs alone, measure, score.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dj_core::analysis::TrackAnalysis;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::music::KeyRelation;
use dj_core::stems::Stem;
use dj_core::timeline::{Clip, Timeline, WarpMap};
use dj_core::transition::{ClipRole, TemplateKind};
use dj_engine::{
    EngineError, RenderRange, StemLoader, TrackLoader, render_range, render_range_metered,
    render_range_with_stems, timeline_length,
};
use dj_planner::{Compiled, PlacedTransition};
use serde::{Deserialize, Serialize};

use crate::causes::Alternative;
use crate::meter::{Curves, Meter};
use crate::metrics::{self, Gates, Scorecard, TransitionMeasure};
use crate::seams::SeamTaps;
use crate::set::{self, SetEntry, SetGates, SetScorecard};
use dj_core::transition::{Declarations, TransitionSpec};

/// Seconds rendered after a clip's audio ends, so effect tails are measured.
const TAIL_S: f64 = 12.0;
/// Seconds of each transition's audio clip before its start and after its end.
const CLIP_MARGIN_S: f64 = 8.0;
/// Longest audio clip written per transition, seconds.
const CLIP_MAX_S: f64 = 45.0;

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    /// Rendering failed.
    #[error("rendering: {0}")]
    Render(#[from] EngineError),
    /// The set and its timeline disagree.
    #[error("{0}")]
    Inconsistent(String),
    /// Writing the audio clips failed.
    #[error("writing {path}: {message}")]
    Write {
        /// File.
        path: PathBuf,
        /// Cause.
        message: String,
    },
    /// The meter could not be created.
    #[error("{0}")]
    Meter(String),
}

/// A song of the audited set.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditTrack {
    /// Display name.
    pub name: String,
    /// Track id, hex.
    pub id: String,
    /// Output time its audio starts, seconds.
    pub start_s: f64,
    /// Output time its audio ends, seconds.
    pub end_s: f64,
    /// Body level, LUFS (what it sounds like when it is going).
    pub body_lufs: f32,
    /// The song alone, with its automation.
    pub curves: Curves,
}

/// A transition of the audited set.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditTransition {
    /// Position in the set (0 is the first transition).
    pub index: usize,
    /// Technique.
    pub template: TemplateKind,
    /// Index of the outgoing song in `tracks`.
    pub from: usize,
    /// Index of the incoming song in `tracks`.
    pub to: usize,
    /// Output time it starts, seconds.
    pub start_s: f64,
    /// Output time of the pivot, seconds.
    pub pivot_s: f64,
    /// Output time the outgoing song is out, seconds.
    pub outgoing_end_s: f64,
    /// Output time it is over, seconds.
    pub end_s: f64,
    /// The measurements.
    pub scorecard: Scorecard,
    /// Audio clip around it, relative to the audit folder, when clips were written.
    pub clip: Option<String>,
    /// Output time the clip starts, seconds.
    pub clip_start_s: f64,
    /// Its variant: family, length and parameters (V2).
    #[serde(default)]
    pub variant: String,
    /// What its technique declares (ADR 0033).
    #[serde(default)]
    pub declares: Declarations,
    /// The cheapest option of every other family into the same song, and why it lost.
    #[serde(default)]
    pub alternatives: Vec<Alternative>,
    /// How it was settled before it played (TX-04): auditioned or predicted, the candidates
    /// rendered and the repairs that made it. Absent in audits before TX-04.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audition: Option<crate::audition::AuditionNote>,
    /// Whether the outgoing song is left just after a hook (TX-05): its exit lies from half a
    /// bar before the end of a hook occurrence to a phrase after it. Absent when the song's
    /// hook or the transition's spec is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_hook: Option<bool>,
    /// The link that helped choose its incoming song (TX-11), when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<dj_core::transition::SongLink>,
}

/// Whether a song left at `exit_s` of its audio is left just after a hook: from half a bar
/// before the end of an occurrence to `phrase_bars` bars after it; `None` without a hook.
fn follows_hook(a: &TrackAnalysis, exit_s: f64, phrase_bars: u32) -> Option<bool> {
    let hook = a.hook.as_ref()?;
    let bar_s = a
        .grid
        .as_ref()
        .map_or(2.0, |g| 60.0 / g.tempo.bpm * f64::from(g.beats_per_bar));
    Some(hook.occurrences.iter().any(|o| {
        exit_s >= o.end_s - bar_s / 2.0 && exit_s <= o.end_s + f64::from(phrase_bars) * bar_s
    }))
}

/// Vocal lines: (start, end) in seconds.
pub type Lines = Vec<(f64, f64)>;

/// What an audit knows beside the compiled set (M10).
#[derive(Clone, Debug, Default)]
pub struct AuditExtras {
    /// Each transition's spec, in order, for variant names (V2); empty when unknown.
    pub specs: Vec<TransitionSpec>,
    /// Songs' vocal lines, in each song's own time, when known (S6, S11): fixture truth now,
    /// the analysis later (AN-03).
    pub vocal_lines: HashMap<TrackId, Vec<(f64, f64)>>,
    /// The style the set was planned with, when it had one (V4's band).
    pub style: Option<f64>,
    /// Stems were ready (V3's gate).
    pub stems: bool,
    /// Per transition, the other families and why they lost, from the planner's trace.
    pub alternatives: Vec<Vec<Alternative>>,
    /// Per transition, how it was settled (TX-04); empty when unknown.
    pub auditions: Vec<crate::audition::AuditionNote>,
    /// Tracks whose stems the renders play ([`audit_with_stems`], TX-06): their stem lanes
    /// and named sources act, and S6 and S9 hear only the stems that sound.
    pub with_stems: std::collections::HashSet<TrackId>,
}

/// A transition's variant: its family, its length in beats, its parameters (ADR 0033), and
/// whether it is an express one.
pub fn variant(spec: &TransitionSpec) -> String {
    spec.variant()
}

/// A whole audit.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Audit {
    /// The gates the transitions were judged by.
    pub gates: Gates,
    /// The songs, in play order.
    pub tracks: Vec<AuditTrack>,
    /// The transitions, in play order.
    pub transitions: Vec<AuditTransition>,
    /// The rendered set.
    pub mix: Curves,
    /// Loudest sample of the mix, dBFS.
    pub mix_peak_dbfs: f32,
    /// The set scorecard, V1 to V8 (M10).
    #[serde(default)]
    pub set: SetScorecard,
    /// The longest time the master limiter held the mix down by more than
    /// [`LIMITER_HOLD_DB`], seconds (M10 EN-04; at most [`LIMITER_HOLD_MAX_S`] to pass).
    #[serde(default)]
    pub limiter_hold_s: f64,
}

/// The limiter's gain reduction [`Audit::limiter_hold_s`] counts, dB.
pub const LIMITER_HOLD_DB: f32 = 3.0;
/// How long the limiter may hold more than [`LIMITER_HOLD_DB`] at a stretch, seconds: past it
/// the mix is audibly squashed (four decks at once without gain staging).
pub const LIMITER_HOLD_MAX_S: f64 = 1.0;

/// The longest run of blocks in which the limiter's gain (one value per block, linear, as
/// [`dj_engine::render_range_metered`] gives them) was more than `over_db` below unity, in
/// seconds.
pub fn limiter_hold_s(gains: &[f32], block_frames: u32, sample_rate_hz: u32, over_db: f32) -> f64 {
    let limit = 10f32.powf(-over_db / 20.0);
    let (mut run, mut longest) = (0usize, 0usize);
    for g in gains {
        run = if *g < limit { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest as f64 * f64::from(block_frames) / f64::from(sample_rate_hz.max(1))
}

/// One transition's audio clip being written while the mix renders.
struct ClipWriter {
    from: u64,
    to: u64,
    path: PathBuf,
    writer: Option<hound::WavWriter<std::io::BufWriter<std::fs::File>>>,
}

/// Output time of a source position (seconds) through a warp map: the first time it plays
/// (a loop plays a position again; ADR 0025).
pub fn output_of(warp: &WarpMap, source_s: f64, sr: f64) -> Option<f64> {
    let frame = source_s * sr;
    warp.anchors.windows(2).find_map(|w| {
        let (a, b) = (w[0], w[1]);
        let from = a.leaves_from();
        (from <= frame && frame <= b.source_frame).then(|| {
            let x = (frame - from) / (b.source_frame - from).max(1e-9);
            (a.output_sample as f64 + x * (b.output_sample - a.output_sample) as f64) / sr
        })
    })
}

/// Phrase starts of a song, in its own time: every section start and every `phrase_bars`
/// bars inside a section.
fn phrase_starts(a: &TrackAnalysis, phrase_bars: u32) -> Vec<f64> {
    let Some(grid) = &a.grid else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for s in &a.sections {
        let mut bar = s.start_bar;
        while bar < s.start_bar + s.bars as i32 {
            if let Some(t) = grid.bar_start_s(bar) {
                out.push(t);
            }
            bar += phrase_bars.max(1) as i32;
        }
    }
    out
}

fn near(times: &[f64], t: f64, tol: f64) -> bool {
    times.iter().any(|x| (x - t).abs() <= tol)
}

/// The value of a lane at output time `t`, or `default` without the lane.
fn lane_value(
    lane: Option<&dj_core::timeline::AutomationLane>,
    t: f64,
    sr: f64,
    default: f32,
) -> f32 {
    lane.and_then(|l| l.value_at((t * sr).round().max(0.0) as u64))
        .unwrap_or(default)
}

/// Whether a transition of `template` and `variant` is a stem technique (V7, TX-06): one of
/// the families that move parts, the vocal-only echo-out, a tease without its vocal or a
/// loop-in (TX-08: its loop is the drums alone).
pub fn uses_stems(template: TemplateKind, variant: &str) -> bool {
    matches!(
        template,
        TemplateKind::VocalSafeBlend
            | TemplateKind::PartSwap
            | TemplateKind::DrumsBridge
            | TemplateKind::AcapellaBridge
            | TemplateKind::HalfDoubleTime
            | TemplateKind::MashupPassage
    ) || (template == TemplateKind::EchoOut && variant.contains("/vocal"))
        || (template == TemplateKind::TeaseRecall && variant.contains("/no-vocal"))
        || template == TemplateKind::LoopIn
}

fn is_synced(t: TemplateKind) -> bool {
    t.is_synced()
}

/// Audits `compiled`: renders the mix and each song alone, measures every transition.
/// `analyses` gives each song's analysis (for downbeats, phrases and keys); `names` their
/// display names; `load` decodes a song. With `out`, a 16-bit WAV clip of the mix around each
/// transition is written into `out/clips/`. `extras` adds what the compiled set does not say
/// (specs, vocal lines, style, why other families lost).
///
/// # Errors
///
/// When rendering fails, a clip cannot be written, or the set and its timeline disagree.
pub fn audit(
    config: &Config,
    compiled: &Compiled,
    analyses: &HashMap<TrackId, Arc<TrackAnalysis>>,
    names: &HashMap<TrackId, String>,
    load: &mut TrackLoader<'_>,
    out: Option<&Path>,
    extras: &AuditExtras,
) -> Result<Audit, AuditError> {
    let extras = AuditExtras {
        with_stems: Default::default(),
        ..extras.clone()
    };
    audit_with_stems(config, compiled, analyses, names, load, None, out, &extras)
}

/// [`audit`], with the stems of the tracks in `extras.with_stems` loaded by `stems` where
/// their clips need them (TX-06), as the live process plays them once they are ready.
///
/// # Errors
///
/// As [`audit`].
#[allow(clippy::too_many_arguments)]
pub fn audit_with_stems(
    config: &Config,
    compiled: &Compiled,
    analyses: &HashMap<TrackId, Arc<TrackAnalysis>>,
    names: &HashMap<TrackId, String>,
    load: &mut TrackLoader<'_>,
    mut stems: Option<&mut StemLoader<'_>>,
    out: Option<&Path>,
    extras: &AuditExtras,
) -> Result<Audit, AuditError> {
    let sr_u = config.engine.sample_rate_hz;
    let sr = f64::from(sr_u);
    let timeline: &Timeline = &compiled.timeline;
    let gates = Gates::default();

    // Which clip plays which song of the set: clip `k` plays the `k`-th song (EN-02); the
    // clips transitions add (a tease, TX-08) come after them.
    let mut clip_of = Vec::with_capacity(compiled.tracks.len());
    for (k, placed) in compiled.tracks.iter().enumerate() {
        if timeline
            .clips
            .get(k)
            .is_none_or(|c| c.media.track_id != placed.track)
        {
            return Err(AuditError::Inconsistent(format!(
                "clip {k} does not play track {}",
                placed.track
            )));
        }
        clip_of.push(k);
    }

    // 1. The mix, as heard, with an audio clip around each transition.
    let frames = timeline_length(timeline, 2.0);
    let mut mix_meter = Meter::new(sr_u, 0.0, false).map_err(AuditError::Meter)?;
    let mut clips: Vec<ClipWriter> = Vec::new();
    if let Some(dir) = out {
        let dir = dir.join("clips");
        std::fs::create_dir_all(&dir).map_err(|e| AuditError::Write {
            path: dir.clone(),
            message: e.to_string(),
        })?;
        for (i, t) in compiled.transitions.iter().enumerate() {
            let from = (t.start_s - CLIP_MARGIN_S).max(0.0);
            // A tease and its recall are one transition (TX-08): the clip holds both.
            let longest = if t.clips.iter().any(|(_, r)| *r == ClipRole::Tease) {
                CLIP_MAX_S + (t.pivot_s - t.start_s).max(0.0)
            } else {
                CLIP_MAX_S
            };
            let to = (t.end_s + CLIP_MARGIN_S).min(from + longest);
            clips.push(ClipWriter {
                from: (from * sr) as u64,
                to: (to * sr) as u64,
                path: dir.join(format!("{:02}.wav", i + 1)),
                writer: None,
            });
        }
    }
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: sr_u,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut position = 0u64;
    let mut peak = 0.0f32;
    let mut seams = SeamTaps::new(timeline, config.engine.stretch.jump_crossfade_ms, None);
    let mut write_error: Option<AuditError> = None;
    let mut limiter_gains = Vec::new();
    {
        let mut sink = |l: &[f32], r: &[f32]| -> Result<(), EngineError> {
            mix_meter.push(l, r);
            seams.push(position, l, r);
            for (i, (lv, rv)) in l.iter().zip(r).enumerate() {
                peak = peak.max(lv.abs()).max(rv.abs());
                let at = position + i as u64;
                for c in &mut clips {
                    if at < c.from || at >= c.to || write_error.is_some() {
                        continue;
                    }
                    if c.writer.is_none() {
                        match hound::WavWriter::create(&c.path, spec) {
                            Ok(w) => c.writer = Some(w),
                            Err(e) => {
                                write_error = Some(AuditError::Write {
                                    path: c.path.clone(),
                                    message: e.to_string(),
                                });
                                continue;
                            }
                        }
                    }
                    if let Some(w) = c.writer.as_mut() {
                        let q = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
                        if let Err(e) = w.write_sample(q(*lv)).and_then(|()| w.write_sample(q(*rv)))
                        {
                            write_error = Some(AuditError::Write {
                                path: c.path.clone(),
                                message: e.to_string(),
                            });
                        }
                    }
                }
            }
            position += l.len() as u64;
            Ok(())
        };
        match stems.as_deref_mut() {
            Some(st) => render_range_with_stems(
                &config.engine,
                timeline,
                &RenderRange::whole(frames),
                load,
                st,
                &mut sink,
                &mut |g| limiter_gains.push(g),
            )?,
            None => render_range_metered(
                &config.engine,
                timeline,
                &RenderRange::whole(frames),
                load,
                &mut sink,
                &mut |g| limiter_gains.push(g),
            )?,
        }
    }
    if let Some(e) = write_error {
        return Err(e);
    }
    for c in clips {
        if let Some(w) = c.writer {
            w.finalize().map_err(|e| AuditError::Write {
                path: c.path.clone(),
                message: e.to_string(),
            })?;
        }
    }
    let mix = mix_meter.finish();

    // 2. Each song alone, with its automation and without the limiter.
    let mut tracks = Vec::with_capacity(compiled.tracks.len());
    for (k, placed) in compiled.tracks.iter().enumerate() {
        let clip: &Clip = &timeline.clips[clip_of[k]];
        let (span_start, span_end) = clip
            .warp
            .span()
            .ok_or_else(|| AuditError::Inconsistent("a clip without anchors".into()))?;
        let from = span_start.saturating_sub(sr_u as u64);
        let to = span_end + (TAIL_S * sr) as u64;
        let mut meter = Meter::new(sr_u, from as f64 / sr, true).map_err(AuditError::Meter)?;
        // With the clips its transitions add of it (EN-02, TX-06): a song split over two
        // decks is still the one song.
        let mut own = vec![clip_of[k]];
        for t in &compiled.transitions {
            for &(j, role) in &t.clips {
                if !matches!(role, ClipRole::Outgoing | ClipRole::Incoming)
                    && timeline
                        .clips
                        .get(j)
                        .is_some_and(|c| c.media.track_id == placed.track)
                {
                    own.push(j);
                }
            }
        }
        let range = RenderRange {
            from,
            frames: (to - from) as usize,
            limiter: false,
            clips: Some(own),
            riser: false,
        };
        let mut sink = |l: &[f32], r: &[f32]| -> Result<(), EngineError> {
            meter.push(l, r);
            Ok(())
        };
        match stems.as_deref_mut() {
            Some(st) => render_range_with_stems(
                &config.engine,
                timeline,
                &range,
                load,
                st,
                &mut sink,
                &mut |_| {},
            )?,
            None => render_range(&config.engine, timeline, &range, load, &mut sink)?,
        }
        let curves = meter.finish();
        tracks.push(AuditTrack {
            name: names
                .get(&placed.track)
                .cloned()
                .unwrap_or_else(|| placed.track.to_string()),
            id: placed.track.to_string(),
            start_s: placed.start_s,
            end_s: placed.end_s,
            body_lufs: metrics::body_level(&curves),
            curves,
        });
    }

    // 3. Each transition.
    let mut transitions = Vec::with_capacity(compiled.transitions.len());
    for (i, t) in compiled.transitions.iter().enumerate() {
        let (ai, bi) = (i, i + 1);
        if bi >= tracks.len()
            || compiled.tracks[ai].track != t.from
            || compiled.tracks[bi].track != t.to
        {
            return Err(AuditError::Inconsistent(format!(
                "transition {i} does not join songs {ai} and {bi}"
            )));
        }
        let (ca, cb) = (&timeline.clips[clip_of[ai]], &timeline.clips[clip_of[bi]]);
        // Its teases (TX-08), by role.
        let teases: Vec<usize> = t
            .clips
            .iter()
            .filter(|(_, r)| *r == ClipRole::Tease)
            .map(|(k, _)| *k)
            .collect();
        let heard: Vec<usize> = [clip_of[ai], clip_of[bi]]
            .into_iter()
            .chain(teases.iter().copied())
            .collect();
        let seam_rises = seams.rises(&heard, t.start_s, t.end_s.max(t.outgoing_end_s));
        let tease_clips: Vec<&Clip> = teases
            .iter()
            .filter_map(|&k| timeline.clips.get(k))
            .collect();
        let scorecard = scorecard(
            config,
            t,
            (ca, cb),
            &tease_clips,
            (analyses.get(&t.from), analyses.get(&t.to)),
            (
                extras.vocal_lines.get(&t.from),
                extras.vocal_lines.get(&t.to),
            ),
            &mix,
            (&tracks[ai].curves, &tracks[bi].curves),
            seam_rises,
            None,
            &gates,
            (
                extras.with_stems.contains(&t.from),
                extras.with_stems.contains(&t.to),
            ),
        );
        let clip_start_s = (t.start_s - CLIP_MARGIN_S).max(0.0);
        let variant = extras
            .specs
            .get(i)
            .filter(|s| s.template == t.template)
            .map_or_else(|| set::family(t.template), variant);
        transitions.push(AuditTransition {
            index: i,
            template: t.template,
            from: ai,
            to: bi,
            start_s: t.start_s,
            pivot_s: t.pivot_s,
            outgoing_end_s: t.outgoing_end_s,
            end_s: t.end_s,
            scorecard,
            clip: out.map(|_| format!("clips/{:02}.wav", i + 1)),
            clip_start_s,
            variant,
            declares: t.declares,
            alternatives: extras.alternatives.get(i).cloned().unwrap_or_default(),
            audition: extras.auditions.get(i).cloned(),
            after_hook: extras
                .specs
                .get(i)
                .filter(|s| s.template == t.template)
                .and_then(|s| {
                    follows_hook(
                        analyses.get(&t.from)?,
                        s.outgoing_s,
                        config.planner.transitions.phrase_bars,
                    )
                }),
            link: extras
                .specs
                .get(i)
                .filter(|s| s.template == t.template)
                .and_then(|s| s.link.clone()),
        });
    }

    let entries: Vec<SetEntry> = transitions
        .iter()
        .zip(&compiled.transitions)
        .map(|(t, placed)| {
            let played = |id: &TrackId| extras.with_stems.contains(id);
            SetEntry {
                family: set::family(t.template),
                variant: t.variant.clone(),
                moment: t.declares.moment,
                stems: uses_stems(t.template, &t.variant)
                    && played(&placed.from)
                    && played(&placed.to),
                link: t.link.as_ref().map(|l| l.kind),
            }
        })
        .collect();
    let bodies: Vec<f32> = tracks.iter().map(|t| t.body_lufs).collect();
    let mut set = set::score_set(
        &entries,
        &bodies,
        extras.style,
        extras.stems,
        &SetGates::default(),
    );
    let spans = |id: TrackId| {
        analyses
            .get(&id)
            .map(|a| (a.bounds.start_s, a.bounds.end_s))
    };
    set::judge_song_length(
        &mut set,
        set::song_length(&extras.specs, &spans),
        extras.style,
    );
    Ok(Audit {
        gates,
        tracks,
        transitions,
        mix,
        mix_peak_dbfs: 20.0 * peak.max(1e-9).log10(),
        set,
        limiter_hold_s: limiter_hold_s(
            &limiter_gains,
            config.engine.block_frames,
            sr_u,
            LIMITER_HOLD_DB,
        ),
    })
}

/// Vocal `lines` of a song (its own time) in output time through `warp`: each line clipped to
/// what the clip plays.
fn lines_out(warp: &WarpMap, lines: &[(f64, f64)], sr: f64) -> Vec<(f64, f64)> {
    if warp.anchors.is_empty() {
        return Vec::new();
    }
    // What the clip plays: with jumps (ADR 0025) not just from the first anchor to the last.
    let frames = warp
        .anchors
        .iter()
        .flat_map(|a| [a.source_frame, a.leaves_from()]);
    let (lo, hi) = frames.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), f| {
        (lo.min(f), hi.max(f))
    });
    let (lo, hi) = (lo / sr, hi / sr);
    lines
        .iter()
        .filter_map(|&(s, e)| {
            let (s, e) = (s.max(lo), e.min(hi));
            if e <= s {
                return None;
            }
            Some((output_of(warp, s, sr)?, output_of(warp, e, sr)?))
        })
        .collect()
}

/// A stem whose gain is below this is not heard (−15 dB, the margin S6 and S9 take for a
/// song; TX-06).
const SILENT_GAIN: f32 = 0.18;
/// The stems that carry notes (S9).
const TONAL: [Stem; 3] = [Stem::Bass, Stem::Other, Stem::Vocals];
/// Resolution of [`silent_spans`], seconds.
const SILENT_STEP_S: f64 = 0.05;

/// Output spans over `clip`'s played span where every stem of `which` is silent: left out of
/// the clip's sources (EN-02) or its stem lane below [`SILENT_GAIN`] (TX-06). Meaningful only
/// where the clip's stems were played.
pub(crate) fn silent_spans(clip: &Clip, which: &[Stem], sr: f64) -> Vec<(f64, f64)> {
    let Some((first, last)) = clip.warp.span() else {
        return Vec::new();
    };
    let lanes = clip.lanes.stems.as_ref();
    let heard = |s: Stem, t: f64| {
        let named = clip.sources.as_ref().is_none_or(|v| v.contains(&s));
        let lane = lanes.and_then(|l| match s {
            Stem::Drums => l.drums.as_ref(),
            Stem::Bass => l.bass.as_ref(),
            Stem::Vocals => l.vocals.as_ref(),
            Stem::Other => l.other.as_ref(),
        });
        named && lane_value(lane, t, sr, 1.0) >= SILENT_GAIN
    };
    let (from, to) = (first as f64 / sr, last as f64 / sr);
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut t = from;
    while t <= to {
        if !which.iter().any(|&s| heard(s, t)) {
            match out.last_mut() {
                Some(last) if (last.1 - t).abs() < 1e-9 => last.1 = t + SILENT_STEP_S,
                _ => out.push((t, t + SILENT_STEP_S)),
            }
        }
        t += SILENT_STEP_S;
    }
    out
}

/// `lines` with the parts inside `off` taken out.
pub(crate) fn without(lines: &[(f64, f64)], off: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for &(s, e) in lines {
        let mut cur = s;
        for &(a, b) in off {
            if b <= cur || a >= e {
                continue;
            }
            if a > cur {
                out.push((cur, a));
            }
            cur = cur.max(b);
        }
        if cur < e {
            out.push((cur, e));
        }
    }
    out
}

/// Seconds of the mix rendered before a transition's start and after its end when one
/// transition is measured on its own ([`score_transition`]): the scorecard looks up to one
/// transition length plus 3 s outside it.
const ONE_MARGIN_S: f64 = 40.0;

/// One transition measured on its own (FB-05).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeasuredTransition {
    /// The scorecard, as `dj audit` would give it.
    pub scorecard: Scorecard,
    /// The mix's momentary loudness around it, LUFS, every 0.1 s.
    pub mix_momentary: Vec<f32>,
    /// Output time of `mix_momentary[0]`, seconds.
    pub mix_start_s: f64,
}

/// Measures one transition `t` played by `timeline`, whose first clip plays the outgoing song
/// and second the incoming one (the excerpt a transition record keeps, ADR 0027). Renders
/// each song alone over its whole clip (for its body level) and the mix around the
/// transition; gives the same scorecard as [`audit`] of the whole set, give or take the
/// limiter's state at the start of the window.
///
/// # Errors
///
/// When rendering fails or the timeline does not have the two clips.
pub fn score_transition(
    config: &Config,
    timeline: &Timeline,
    t: &PlacedTransition,
    analyses: &HashMap<TrackId, Arc<TrackAnalysis>>,
    load: &mut TrackLoader<'_>,
) -> Result<MeasuredTransition, AuditError> {
    let sr_u = config.engine.sample_rate_hz;
    let sr = f64::from(sr_u);
    // The transition's clips by role (EN-02): a tease is a second clip of the incoming song,
    // so the song's first clip is not necessarily its entry. Roles whose index does not
    // play the right song in `timeline` (an excerpt numbered otherwise) fall back to the
    // first clip of the song.
    let plays = |k: usize, id: TrackId| {
        timeline
            .clips
            .get(k)
            .is_some_and(|c| c.media.track_id == id)
    };
    let by_role = |role: ClipRole, id: TrackId| {
        t.clips
            .iter()
            .find(|(k, r)| *r == role && plays(*k, id))
            .map(|(k, _)| *k)
            .or_else(|| timeline.clips.iter().position(|c| c.media.track_id == id))
            .ok_or_else(|| AuditError::Inconsistent(format!("no clip plays track {id}")))
    };
    let (ka, kb) = (
        by_role(ClipRole::Outgoing, t.from)?,
        by_role(ClipRole::Incoming, t.to)?,
    );
    let teases: Vec<usize> = t
        .clips
        .iter()
        .filter(|(k, r)| *r == ClipRole::Tease && *k != kb && plays(*k, t.to))
        .map(|(k, _)| *k)
        .collect();
    let mut alone = |k: usize| -> Result<Curves, AuditError> {
        let clip = &timeline.clips[k];
        let (span_start, span_end) = clip
            .warp
            .span()
            .ok_or_else(|| AuditError::Inconsistent("a clip without anchors".into()))?;
        let from = span_start.saturating_sub(sr_u as u64);
        let to = span_end + (TAIL_S * sr) as u64;
        // The incoming song alone is all its clips: its entry and its tease.
        let mut own = vec![k];
        if k == kb {
            own.extend(&teases);
        }
        let from = own
            .iter()
            .filter_map(|&j| timeline.clips.get(j)?.warp.span())
            .map(|(s, _)| s.saturating_sub(sr_u as u64))
            .fold(from, u64::min);
        let mut meter = Meter::new(sr_u, from as f64 / sr, true).map_err(AuditError::Meter)?;
        let range = RenderRange {
            from,
            frames: (to - from) as usize,
            limiter: false,
            clips: Some(own),
            riser: false,
        };
        let mut sink = |l: &[f32], r: &[f32]| -> Result<(), EngineError> {
            meter.push(l, r);
            Ok(())
        };
        render_range(&config.engine, timeline, &range, load, &mut sink)?;
        Ok(meter.finish())
    };
    let (curves_a, curves_b) = (alone(ka)?, alone(kb)?);
    let heard: Vec<usize> = [ka, kb].into_iter().chain(teases.iter().copied()).collect();
    // On the whole set's meter grid (steps from time 0), so a hard edge falls in the same
    // momentary windows as in the audit of the whole set.
    let from_s =
        ((t.start_s - ONE_MARGIN_S).max(0.0) / crate::meter::STEP_S).floor() * crate::meter::STEP_S;
    let to_s = t.end_s.max(t.outgoing_end_s) + ONE_MARGIN_S;
    let from = (from_s * sr).round() as u64;
    let mut meter = Meter::new(sr_u, from as f64 / sr, false).map_err(AuditError::Meter)?;
    let range = RenderRange {
        from,
        frames: ((to_s - from_s) * sr) as usize,
        limiter: true,
        clips: Some(heard.clone()),
        riser: true,
    };
    let mut seams = SeamTaps::new(
        timeline,
        config.engine.stretch.jump_crossfade_ms,
        Some(&heard),
    );
    let mut position = from;
    let mut sink = |l: &[f32], r: &[f32]| -> Result<(), EngineError> {
        meter.push(l, r);
        seams.push(position, l, r);
        position += l.len() as u64;
        Ok(())
    };
    render_range(&config.engine, timeline, &range, load, &mut sink)?;
    let mix = meter.finish();
    let seam_rises = seams.rises(&heard, t.start_s, t.end_s.max(t.outgoing_end_s));
    let tease_clips: Vec<&Clip> = teases
        .iter()
        .filter_map(|&k| timeline.clips.get(k))
        .collect();
    let scorecard = scorecard(
        config,
        t,
        (&timeline.clips[ka], &timeline.clips[kb]),
        &tease_clips,
        (analyses.get(&t.from), analyses.get(&t.to)),
        (None, None),
        &mix,
        (&curves_a, &curves_b),
        seam_rises,
        None,
        &Gates::default(),
        (false, false),
    );
    Ok(MeasuredTransition {
        scorecard,
        mix_start_s: mix.start_s,
        mix_momentary: mix.momentary,
    })
}

/// The scorecard of one transition `t`, played by clips `ca` (outgoing) and `cb` (incoming),
/// from the mix and each song alone (against `bodies` when given, else each song's curves).
/// The one definition: [`audit`], [`score_transition`] and the audition all use it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn scorecard(
    config: &Config,
    t: &PlacedTransition,
    (ca, cb): (&Clip, &Clip),
    teases: &[&Clip],
    (aa, ab): (Option<&Arc<TrackAnalysis>>, Option<&Arc<TrackAnalysis>>),
    (va, vb): (Option<&Lines>, Option<&Lines>),
    mix: &Curves,
    (curves_a, curves_b): (&Curves, &Curves),
    seam_rises_db: Vec<f32>,
    bodies: Option<metrics::Bodies>,
    gates: &Gates,
    stems: (bool, bool),
) -> Scorecard {
    let sr = f64::from(config.engine.sample_rate_hz);
    let phrase_bars = config.planner.transitions.phrase_bars;
    let downbeats = |an: Option<&Arc<TrackAnalysis>>, clip: &Clip| -> Vec<f64> {
        an.and_then(|a| a.grid.as_ref())
            .map(|g| {
                g.downbeats()
                    .filter_map(|b| output_of(&clip.warp, b.time_s, sr))
                    .collect()
            })
            .unwrap_or_default()
    };
    let beats = |an: Option<&Arc<TrackAnalysis>>, clip: &Clip| -> Vec<f64> {
        an.and_then(|a| a.grid.as_ref())
            .map(|g| {
                g.beats
                    .iter()
                    .filter_map(|b| output_of(&clip.warp, b.time_s, sr))
                    .collect()
            })
            .unwrap_or_default()
    };
    let ratio_at = |clip: &Clip, at: f64| {
        clip.warp
            .ratio_at((at * sr).round().max(0.0) as u64)
            .unwrap_or(1.0)
    };
    let beat_s = aa.and_then(|a| a.grid.as_ref()).map_or(0.5, |g| {
        60.0 / g.tempo.bpm / ratio_at(ca, t.pivot_s).max(1e-3)
    });
    let tol = (beat_s / 8.0).max(0.03);
    // A short family may leave and enter on a half phrase (TX-05, ADR 0050; ADR 0022 amended).
    let bars = if t.template.is_short() {
        (phrase_bars / 2).max(1)
    } else {
        phrase_bars
    };
    // Where each song is at the pivot in its own time: what it has played, counted through
    // its jumps (a roll into a drop, TX-09, loops A's last bar; A is still left where the
    // unrolled song would be).
    let on_phrase = |an: Option<&Arc<TrackAnalysis>>, clip: &Clip, played: bool| -> Option<bool> {
        let a = an?;
        let at = (t.pivot_s * sr).round().max(0.0) as u64;
        let src = if played {
            clip.warp.played_at(at)
        } else {
            clip.warp.source_at(at)
        }? / sr;
        Some(near(&phrase_starts(a, bars), src, tol))
    };
    let pitch = |clip: &Clip, at: f64| lane_value(clip.lanes.pitch_semitones.as_ref(), at, sr, 0.0);
    let keys_clash = match (aa.and_then(|a| a.key.key), ab.and_then(|b| b.key.key)) {
        (Some(ka), Some(kb)) => {
            let ka = ka.transpose(pitch(ca, t.pivot_s).round() as i32);
            let kb = kb.transpose(pitch(cb, t.pivot_s).round() as i32);
            Some(ka.relation(kb) == KeyRelation::Clash)
        }
        _ => None,
    };
    let mut max_stretch = 0.0f64;
    let mut max_pitch = 0.0f64;
    let mut s = t.start_s;
    while s <= t.outgoing_end_s {
        for clip in [ca, cb].into_iter().chain(teases.iter().copied()) {
            if clip.warp.span().is_some_and(|(a, b)| {
                let x = (s * sr) as u64;
                a <= x && x <= b
            }) {
                max_stretch = max_stretch.max((ratio_at(clip, s) - 1.0).abs());
                max_pitch = max_pitch.max(f64::from(pitch(clip, s)).abs());
            }
        }
        s += 0.25;
    }
    // After a tease (TX-08) the real transition starts where B's own clip does (or its ramp,
    // before the pivot).
    let main_start_s = if teases.is_empty() {
        t.start_s
    } else {
        cb.warp
            .span()
            .map_or(t.pivot_s, |(s, _)| s as f64 / sr)
            .min(t.pivot_s)
            .max(t.start_s)
    };
    // A double drop (TX-09) leaves A over its last bar.
    let exit_s = (t.template == TemplateKind::DoubleDrop).then(|| {
        let bpb = aa
            .and_then(|a| a.grid.as_ref())
            .map_or(4, |g| g.beats_per_bar.max(1));
        t.outgoing_end_s - f64::from(bpb) * beat_s
    });
    let measure = TransitionMeasure {
        start_s: t.start_s,
        main_start_s,
        exit_s,
        pivot_s: t.pivot_s,
        outgoing_end_s: t.outgoing_end_s.max(t.pivot_s),
        end_s: t.end_s.max(t.outgoing_end_s),
        synced: is_synced(t.template),
        declares_drop: t.declares.moment,
        declares_build: t.declares.build,
        beat_s,
        a_beats_s: beats(aa, ca),
        a_downbeats_s: downbeats(aa, ca),
        b_downbeats_s: downbeats(ab, cb),
        exit_on_phrase: on_phrase(aa, ca, true),
        entry_on_phrase: on_phrase(ab, cb, false),
        keys_clash,
        max_stretch,
        max_pitch,
        predicted: t.predicted,
        predicted_bass_clash_beats: t.predicted_bass_clash_beats,
        declares_moment: t.declares.moment,
        echoes_out: t.template == TemplateKind::EchoOut,
        // With its stems played, a line counts only where its vocal stem is heard (TX-06).
        a_vocal_lines: va.map(|l| {
            let lines = lines_out(&ca.warp, l, sr);
            if stems.0 {
                without(&lines, &silent_spans(ca, &[Stem::Vocals], sr))
            } else {
                lines
            }
        }),
        // A tease's lines count too (TX-08): where it leaves B's vocal out and B's stems play,
        // they are silent.
        b_vocal_lines: vb.map(|l| {
            let mut all = Vec::new();
            for clip in std::iter::once(cb).chain(teases.iter().copied()) {
                let lines = lines_out(&clip.warp, l, sr);
                all.extend(if stems.1 {
                    without(&lines, &silent_spans(clip, &[Stem::Vocals], sr))
                } else {
                    lines
                });
            }
            all.sort_by(|x, y| x.0.total_cmp(&y.0));
            all
        }),
        a_tonal_off: if stems.0 {
            silent_spans(ca, &TONAL, sr)
        } else {
            Vec::new()
        },
        b_tonal_off: if stems.1 {
            silent_spans(cb, &TONAL, sr)
        } else {
            Vec::new()
        },
        seam_rises_db,
    };
    let bodies = bodies.unwrap_or_else(|| metrics::Bodies::of(curves_a, curves_b));
    metrics::score_with(&measure, mix, curves_a, curves_b, bodies, gates)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use dj_core::ids::{Digest, TrackId};
    use dj_core::timeline::{
        AutomationLane, CurveShape, DeckLanes, LanePoint, MediaRef, StemLanes, WarpAnchor,
    };

    use super::*;

    /// A clip playing 10 s natively, its vocal lane up until 4 s and down after.
    fn clip(sr: f64, sources: Option<Vec<Stem>>) -> Clip {
        let point = |at: f64, value: f32| LanePoint {
            at: (at * sr) as u64,
            value,
            shape: CurveShape::Hold,
        };
        Clip {
            deck: 0,
            media: MediaRef {
                track_id: TrackId(Digest::of_bytes(b"song")),
                path: None,
            },
            trim_db: 0.0,
            warp: WarpMap {
                anchors: vec![
                    WarpAnchor {
                        output_sample: 0,
                        source_frame: 0.0,
                        jump_to: None,
                    },
                    WarpAnchor {
                        output_sample: (10.0 * sr) as u64,
                        source_frame: 10.0 * sr,
                        jump_to: None,
                    },
                ],
            },
            lanes: DeckLanes {
                stems: Some(StemLanes {
                    vocals: Some(AutomationLane {
                        points: vec![point(0.0, 1.0), point(4.0, 0.0)],
                    }),
                    ..StemLanes::default()
                }),
                ..DeckLanes::default()
            },
            sources,
        }
    }

    #[test]
    fn a_line_counts_only_where_its_vocal_is_heard() {
        let sr = 48_000.0;
        let off = silent_spans(&clip(sr, None), &[Stem::Vocals], sr);
        assert_eq!(off.len(), 1);
        assert!((off[0].0 - 4.0).abs() < 0.06 && off[0].1 >= 10.0, "{off:?}");
        let lines = without(&[(1.0, 2.0), (3.0, 6.0), (7.0, 8.0)], &off);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], (1.0, 2.0));
        assert!((lines[1].0 - 3.0).abs() < 1e-9 && (lines[1].1 - 4.0).abs() < 0.06);
        // A clip that does not name the vocal never sounds it; the instrument stems are heard
        // throughout, so the tonal parts are never all silent.
        let split = clip(sr, Some(vec![Stem::Drums, Stem::Bass, Stem::Other]));
        let off = silent_spans(&split, &[Stem::Vocals], sr);
        assert!(off[0].0 < 1e-9 && off.len() == 1, "{off:?}");
        assert!(silent_spans(&split, &TONAL, sr).is_empty());
    }
}
