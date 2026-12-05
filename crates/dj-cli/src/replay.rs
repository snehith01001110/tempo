//! `dj feedback replay` (FB-07): plan every rated situation again with this build.
//!
//! Approval of future sets is the proof, but it arrives slowly. Replaying the cases the host
//! already judged says within minutes whether a change moved them: a thumbs-down case should
//! come out differently, with the measurement behind its reason improved; a thumbs-up case
//! should come out the same, or no worse.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Context;
use clap::Args;
use dj_analysis::decode::file_decoder;
use dj_audit::Scorecard;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::timeline::Timeline;
use dj_core::transition::TransitionSpec;
use dj_engine::{EngineError, RenderRange, TrackBuffer, WavSink, render_range};
use dj_planner::{CostParts, Planner, SetPlan, SetState, Step, compile};
use dj_server::record::TransitionRecord;
use dj_server::{Cause, Reason, Verdict};
use serde::Serialize;

use crate::analyze::{Common, load_config};
use crate::feedback::{Log, state_dir};
use crate::report_feedback::gates_of;

/// `dj feedback replay`.
#[derive(Debug, Args)]
pub(crate) struct ReplayArgs {
    /// The folder the sets were played from.
    pub(crate) dir: PathBuf,
    #[command(flatten)]
    pub(crate) common: Common,
    /// Where the records are (default: $DJ_HOME).
    #[arg(long)]
    pub(crate) state_dir: Option<PathBuf>,
    /// Where to write `replay.json`, `summary.json` and the clips of changed cases.
    #[arg(long, default_value = "target/feedback/replay")]
    pub(crate) out: PathBuf,
    /// Do not write audio clips.
    #[arg(long)]
    pub(crate) no_clips: bool,
    /// Analysis worker processes (default: from config).
    #[arg(long)]
    pub(crate) workers: Option<usize>,
}

/// What became of a rated case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    /// Thumbs down, planned the same way: still open.
    DownUnchanged,
    /// Thumbs down, planned differently, and the measurement behind a reason improved.
    DownImproved,
    /// Thumbs down, planned differently, with no reason a measurement can check: needs ears.
    DownNeedsEars,
    /// Thumbs down, planned differently, and no reason's measurement improved.
    DownNotImproved,
    /// Thumbs up, planned the same way.
    UpKept,
    /// Thumbs up, planned differently, and no gate is worse.
    UpNoWorse,
    /// Thumbs up, planned differently, and a gate is worse: a regression risk.
    UpWorse,
}

/// Whether two recipes are the same for the replay: technique, exit bar, entry bar and length.
pub(crate) fn same_recipe(a: &TransitionSpec, b: &TransitionSpec) -> bool {
    a.template == b.template
        && a.outgoing_bar == b.outgoing_bar
        && a.incoming_bar == b.incoming_bar
        && a.length_beats == b.length_beats
        && (a.outgoing_s - b.outgoing_s).abs() < 0.05
        && (a.incoming_s - b.incoming_s).abs() < 0.05
}

/// The values a gate (failure-name prefix) is judged on, larger worse.
fn gate_values(c: &Scorecard, gate: &str) -> Vec<f32> {
    match gate {
        "hole" => vec![c.hole_lu],
        "jump" => vec![c.jump_db],
        "exit below body" => vec![c.exit_lu],
        "entry below body" => vec![c.entry_lu],
        "bass clash" => vec![c.bass_clash_beats],
        "beat offset" => c.beat_median_ms.into_iter().collect(),
        "key clash" => c.key_clash_s.into_iter().collect(),
        "downbeats" => c
            .downbeats_match
            .map(|m| if m { 0.0 } else { 1.0 })
            .into_iter()
            .collect(),
        "exit or entry off the phrase" => c
            .on_phrase
            .map(|m| if m { 0.0 } else { 1.0 })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// Smallest change that counts as an improvement or a worsening.
const EPS: f32 = 0.1;

/// Classifies a rated case from its old and new recipes and measurements.
pub(crate) fn classify(
    verdict: Verdict,
    reasons: &[Reason],
    same: bool,
    old: &Scorecard,
    new: &Scorecard,
) -> Outcome {
    match (verdict, same) {
        (Verdict::Down, true) => Outcome::DownUnchanged,
        (Verdict::Up, true) => Outcome::UpKept,
        (Verdict::Down, false) => {
            let gates: Vec<&str> = reasons
                .iter()
                .flat_map(|r| gates_of(*r).iter().copied())
                .collect();
            if gates.is_empty() {
                return Outcome::DownNeedsEars;
            }
            let improved = gates.iter().any(|g| {
                let (o, n) = (gate_values(old, g), gate_values(new, g));
                o.iter().zip(&n).any(|(o, n)| n < &(o - EPS))
                    || (old.failures.iter().any(|f| f.starts_with(g))
                        && !new.failures.iter().any(|f| f.starts_with(g)))
            });
            if improved {
                Outcome::DownImproved
            } else {
                Outcome::DownNotImproved
            }
        }
        (Verdict::Up, false) => {
            let worse = new.failures.iter().any(|f| {
                !old.failures
                    .iter()
                    .any(|o| o.split(' ').next() == f.split(' ').next())
            });
            if worse {
                Outcome::UpWorse
            } else {
                Outcome::UpNoWorse
            }
        }
    }
}

/// One rated case replayed.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Case {
    pub(crate) id: String,
    pub(crate) build: String,
    pub(crate) verdict: Verdict,
    pub(crate) reasons: Vec<Reason>,
    pub(crate) outcome: Outcome,
    pub(crate) old_template: String,
    pub(crate) new_template: String,
    /// For a song-choice rating: the song this build would choose, when it differs.
    pub(crate) new_song: Option<String>,
    pub(crate) old_failures: Vec<String>,
    pub(crate) new_failures: Vec<String>,
    pub(crate) clips: Option<(String, String)>,
}

/// The aggregate (no names).
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct ReplaySummary {
    pub(crate) cases: usize,
    pub(crate) skipped: usize,
    pub(crate) counts: Vec<(Outcome, usize)>,
    /// (downs changed and improved + ups kept or no worse) / cases.
    pub(crate) benchmark: Option<f64>,
    pub(crate) song_changes: usize,
}

/// The score of a set of outcomes.
pub(crate) fn benchmark(outcomes: &[Outcome]) -> Option<f64> {
    if outcomes.is_empty() {
        return None;
    }
    let good = outcomes
        .iter()
        .filter(|o| {
            matches!(
                o,
                Outcome::DownImproved | Outcome::UpKept | Outcome::UpNoWorse
            )
        })
        .count();
    Some(good as f64 / outcomes.len() as f64)
}

/// Where the outgoing song starts in a replayed plan: a minute before the exit, or its start.
const LEAD_IN_S: f64 = 60.0;

/// Compiles the one-transition set `outgoing → step` (the outgoing song from `first_start_s`).
fn excerpt(
    planner: &Planner,
    config: &Config,
    first: TrackId,
    first_start_s: f64,
    step: Step,
) -> anyhow::Result<(Timeline, dj_planner::PlacedTransition)> {
    let plan = SetPlan {
        first,
        first_start_s,
        fade_in_s: 0.0,
        steps: vec![step],
    };
    let compiled = compile(planner, &plan, config)?;
    let placed = compiled
        .transitions
        .first()
        .cloned()
        .context("the replayed plan has no transition")?;
    Ok((compiled.timeline, placed))
}

/// The situation a record was planned in, as a planner state.
fn situation(r: &TransitionRecord, planner: &Planner) -> SetState {
    let mut history = r.situation.played.clone();
    history.push(r.spec.outgoing);
    SetState {
        history,
        current_pitch: r.situation.outgoing_pitch,
        current_free_from_s: r.situation.outgoing_free_from_s,
        set_length: planner.len(),
        recent: r.situation.recent.clone(),
        seed: r.situation.seed.unwrap_or(0),
    }
}

/// What this build plans in a record's situation, into the same song.
fn replan(r: &TransitionRecord, planner: &Planner) -> anyhow::Result<Step> {
    let state = situation(r, planner);
    let to = r.spec.incoming;
    Ok(match r.situation.skip_window {
        Some(window) => planner.skip(&state, window, &[to], r.cause == Cause::Sooner)?,
        None => planner.transition(&state, to, r.spec.express)?,
    })
}

#[allow(clippy::print_stdout)]
pub(crate) fn run(args: ReplayArgs) -> anyhow::Result<ExitCode> {
    let config = load_config(args.common.config.as_deref())?;
    let log = Log::read(&state_dir(args.state_dir.as_deref()))?;
    let library =
        crate::library::tracks(&args.dir, &args.common, args.workers, &config, false, None)?;
    let mut planner = Planner::new(library.plan.clone(), &config);
    planner.add_mashups(&library.mashups);
    let analyses: HashMap<TrackId, Arc<dj_core::analysis::TrackAnalysis>> = library
        .plan
        .iter()
        .filter_map(|t| t.analysis.clone().map(|a| (t.id, a)))
        .collect();
    let sr = config.engine.sample_rate_hz;
    let decoder = file_decoder().clone();
    let mut cache: HashMap<TrackId, Arc<TrackBuffer>> = HashMap::new();
    let clips_dir = args.out.join("clips");
    if !args.no_clips {
        std::fs::create_dir_all(&clips_dir)
            .with_context(|| format!("creating {}", clips_dir.display()))?;
    }
    let mut cases = Vec::new();
    let mut skipped = 0;
    let mut song_changes = 0;
    for (r, f) in log.rated() {
        let ids = [r.spec.outgoing, r.spec.incoming];
        if ids.iter().any(|id| !planner.contains(*id)) {
            skipped += 1;
            continue;
        }
        cache.retain(|id, _| ids.contains(id));
        let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
            if let Some(b) = cache.get(&id) {
                return Ok(Arc::clone(b));
            }
            let path = library
                .paths
                .get(&id)
                .ok_or_else(|| EngineError::Load(format!("no file for track {id}")))?;
            let b = Arc::new(TrackBuffer::load(&decoder, path, sr)?);
            cache.insert(id, Arc::clone(&b));
            Ok(b)
        };
        // At the style the transition was planned at (TX-10); records before it, the config's.
        planner.set_style(r.style.unwrap_or(config.planner.variety.style));
        let new = match replan(r, &planner) {
            Ok(s) => s,
            Err(e) => {
                println!("{}: could not plan again: {e}", r.id);
                skipped += 1;
                continue;
            }
        };
        let first_start_s = (r.spec.outgoing_s.min(new.transition.outgoing_s) - LEAD_IN_S)
            .max(0.0)
            .min(r.situation.outgoing_free_from_s.max(0.0));
        let old_step = Step {
            track: r.spec.incoming,
            transition: r.spec.clone(),
            cost: r.cost,
            parts: CostParts::default(),
            free_from_s: r.spec.incoming_s + r.spec.length_s,
            cut_short: None,
        };
        let same = same_recipe(&r.spec, &new.transition);
        let (old_t, old_p) = excerpt(&planner, &config, r.spec.outgoing, first_start_s, old_step)?;
        let old = dj_audit::score_transition(&config, &old_t, &old_p, &analyses, &mut load)?;
        let (new_score, clips) = if same {
            (old.scorecard.clone(), None)
        } else {
            let (new_t, new_p) = excerpt(
                &planner,
                &config,
                r.spec.outgoing,
                first_start_s,
                new.clone(),
            )?;
            let scored = dj_audit::score_transition(&config, &new_t, &new_p, &analyses, &mut load)?;
            let clips = if args.no_clips {
                None
            } else {
                let name = r.id.replace(':', "-");
                let a = clips_dir.join(format!("{name}-old.wav"));
                let b = clips_dir.join(format!("{name}-new.wav"));
                write_clip(&config, &old_t, &old_p, &a, &mut load)?;
                write_clip(&config, &new_t, &new_p, &b, &mut load)?;
                Some((
                    format!("clips/{name}-old.wav"),
                    format!("clips/{name}-new.wav"),
                ))
            };
            (scored.scorecard, clips)
        };
        // A song-choice rating: would this build choose another song?
        let new_song = if f
            .reasons
            .iter()
            .any(|x| matches!(x, Reason::WrongSong | Reason::GreatSong))
        {
            planner
                .next(&situation(r, &planner))
                .filter(|s| s.track != r.spec.incoming)
                .map(|s| library.name(s.track))
        } else {
            None
        };
        if new_song.is_some() {
            song_changes += 1;
        }
        cases.push(Case {
            id: r.id.clone(),
            build: format!("{} · planner {}", r.build.commit, r.build.planner_version),
            verdict: f.verdict,
            reasons: f.reasons.clone(),
            outcome: classify(f.verdict, &f.reasons, same, &old.scorecard, &new_score),
            old_template: template_name(&r.spec),
            new_template: template_name(&new.transition),
            new_song,
            old_failures: old.scorecard.failures.clone(),
            new_failures: new_score.failures,
            clips,
        });
    }
    let outcomes: Vec<Outcome> = cases.iter().map(|c| c.outcome).collect();
    let mut counts: Vec<(Outcome, usize)> = Vec::new();
    for o in &outcomes {
        match counts.iter_mut().find(|(k, _)| k == o) {
            Some((_, n)) => *n += 1,
            None => counts.push((*o, 1)),
        }
    }
    let summary = ReplaySummary {
        cases: cases.len(),
        skipped,
        counts,
        benchmark: benchmark(&outcomes),
        song_changes,
    };
    std::fs::create_dir_all(&args.out)?;
    std::fs::write(
        args.out.join("replay.json"),
        serde_json::to_string_pretty(&cases)?,
    )?;
    std::fs::write(
        args.out.join("summary.json"),
        serde_json::to_string_pretty(&summary)?,
    )?;
    println!(
        "replayed {} rated transitions ({} skipped); benchmark {}",
        summary.cases,
        summary.skipped,
        summary
            .benchmark
            .map_or("—".into(), |b| format!("{:.0} %", b * 100.0))
    );
    for (o, n) in &summary.counts {
        println!("  {}: {n}", serde_json::to_string(o)?.trim_matches('"'));
    }
    println!("details: {}", args.out.join("replay.json").display());
    Ok(ExitCode::SUCCESS)
}

fn template_name(spec: &TransitionSpec) -> String {
    serde_json::to_value(spec.template)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Writes the mix around a transition (8 s either side) to a 16-bit WAV.
fn write_clip(
    config: &Config,
    timeline: &Timeline,
    t: &dj_planner::PlacedTransition,
    path: &std::path::Path,
    load: &mut dj_engine::TrackLoader<'_>,
) -> anyhow::Result<()> {
    let sr = f64::from(config.engine.sample_rate_hz);
    let from_s = (t.start_s - 8.0).max(0.0);
    let to_s = t.end_s.max(t.outgoing_end_s) + 8.0;
    let mut sink = WavSink::create(path, config.engine.sample_rate_hz)?;
    {
        let mut write = |l: &[f32], r: &[f32]| sink.write(l, r);
        render_range(
            &config.engine,
            timeline,
            &RenderRange {
                from: (from_s * sr) as u64,
                frames: ((to_s - from_s) * sr) as usize,
                limiter: true,
                clips: None,
                riser: true,
            },
            load,
            &mut write,
        )?;
    }
    sink.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(hole: f32, failures: &[&str]) -> Scorecard {
        Scorecard {
            hole_lu: hole,
            failures: failures.iter().map(|s| (*s).to_owned()).collect(),
            ..Scorecard::default()
        }
    }

    #[test]
    fn kept_improved_and_regressed_cases_are_told_apart() {
        let dipped = [Reason::LevelDipped];
        // Same recipe: kept, or still open.
        assert_eq!(
            classify(Verdict::Up, &[], true, &card(1.0, &[]), &card(1.0, &[])),
            Outcome::UpKept
        );
        assert_eq!(
            classify(
                Verdict::Down,
                &dipped,
                true,
                &card(5.0, &["hole 5.0 LU (gate 3.0)"]),
                &card(5.0, &[])
            ),
            Outcome::DownUnchanged
        );
        // A thumbs-down hole that the new recipe fills.
        assert_eq!(
            classify(
                Verdict::Down,
                &dipped,
                false,
                &card(5.0, &["hole 5.0 LU (gate 3.0)"]),
                &card(1.0, &[])
            ),
            Outcome::DownImproved
        );
        assert_eq!(
            classify(
                Verdict::Down,
                &dipped,
                false,
                &card(2.0, &[]),
                &card(2.0, &[])
            ),
            Outcome::DownNotImproved
        );
        assert_eq!(
            classify(
                Verdict::Down,
                &[Reason::TooPlain],
                false,
                &card(2.0, &[]),
                &card(2.0, &[])
            ),
            Outcome::DownNeedsEars
        );
        // A thumbs-up case that now fails a gate it passed.
        assert_eq!(
            classify(
                Verdict::Up,
                &[],
                false,
                &card(1.0, &[]),
                &card(4.0, &["hole 4.0 LU (gate 3.0)"])
            ),
            Outcome::UpWorse
        );
        assert_eq!(
            classify(Verdict::Up, &[], false, &card(1.0, &[]), &card(1.5, &[])),
            Outcome::UpNoWorse
        );
    }

    #[test]
    fn the_benchmark_counts_what_went_right() {
        let o = [
            Outcome::DownImproved,
            Outcome::DownUnchanged,
            Outcome::UpKept,
            Outcome::UpWorse,
        ];
        assert_eq!(benchmark(&o), Some(0.5));
        assert_eq!(benchmark(&[]), None);
    }
}
