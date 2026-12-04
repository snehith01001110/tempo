//! `dj audit`: plan a set through a folder, render it, and measure every transition against
//! the scorecard (ADR 0022). Writes `audit.json`, `report.html`, `timeline.json` (what was
//! rendered, for `dj render --timeline`) and audio clips.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Context;
use clap::Args;
use dj_analysis::decode::file_decoder;
use dj_core::ids::TrackId;
use dj_engine::{EngineError, TrackBuffer};
use dj_planner::{Planner, SetPlan, SetState, compile};

use crate::analyze::{Common, load_config};

/// `dj audit`.
#[derive(Debug, Args)]
pub(crate) struct AuditArgs {
    /// Folder of audio files.
    pub(crate) dir: PathBuf,
    #[command(flatten)]
    pub(crate) common: Common,
    /// Where to write `audit.json`, `report.html`, `timeline.json` and `clips/` (created if
    /// needed).
    #[arg(long)]
    pub(crate) out: PathBuf,
    /// Varies the set: 0 lets the planner choose the opening song; any other value opens with
    /// a different song, so one library gives many different transitions.
    #[arg(long, default_value_t = 0)]
    pub(crate) seed: u64,
    /// Several sets, one per seed (comma-separated), each in `<out>/seed-<n>/`, with one
    /// summary over all of them. Overrides `--seed`.
    #[arg(long, value_delimiter = ',')]
    pub(crate) seeds: Vec<u64>,
    /// Style, 0 (regular) to 1 (funky). Recorded with the audit; it steers the planner once
    /// the planner has a style (TR-13).
    #[arg(long)]
    pub(crate) style: Option<f64>,
    /// Analysis worker processes (default: from config).
    #[arg(long)]
    pub(crate) workers: Option<usize>,
    /// Do not write audio clips.
    #[arg(long)]
    pub(crate) no_clips: bool,
    /// Also write the aggregate numbers (no names in them) as JSON to this file.
    #[arg(long)]
    pub(crate) summary: Option<PathBuf>,
    /// Also measure every transition on its own, as the live process does (FB-05), and print
    /// the largest difference from the whole-set audit.
    #[arg(long, hide = true)]
    pub(crate) check_single: bool,
    /// Take each song's vocal lines from a fixture's ground truth beside it
    /// (`<name>.truth.json`), for S6 and S11. Fixture folders only.
    #[arg(long)]
    pub(crate) vocals_from_truth: bool,
}

/// The vocal lines in a fixture's ground truth file (`dj-fixtures` writes it beside the WAV).
#[derive(serde::Deserialize)]
struct TruthVocals {
    #[serde(default)]
    vocal_lines: Vec<TruthSpan>,
}

#[derive(serde::Deserialize)]
struct TruthSpan {
    start_s: f64,
    end_s: f64,
}

/// Vocal lines from the ground truth beside each file, where there is one.
fn truth_vocals(
    paths: &HashMap<TrackId, PathBuf>,
) -> anyhow::Result<HashMap<TrackId, Vec<(f64, f64)>>> {
    let mut out = HashMap::new();
    for (id, path) in paths {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let truth = path.with_file_name(format!("{stem}.truth.json"));
        if !truth.exists() {
            continue;
        }
        let t: TruthVocals = serde_json::from_str(
            &std::fs::read_to_string(&truth)
                .with_context(|| format!("reading {}", truth.display()))?,
        )
        .with_context(|| format!("reading {}", truth.display()))?;
        out.insert(
            *id,
            t.vocal_lines.iter().map(|s| (s.start_s, s.end_s)).collect(),
        );
    }
    Ok(out)
}

/// For each step of `plan`, the cheapest option of every other family into the same song and
/// why it lost (GW-03's cause table).
fn alternatives(
    planner: &Planner,
    plan: &SetPlan,
    config: &dj_core::config::Config,
) -> anyhow::Result<Vec<Vec<dj_audit::causes::Alternative>>> {
    use dj_audit::causes::{PairFacts, alternatives, full, tempo_gap};
    let order = plan.order();
    let mut out = Vec::with_capacity(plan.steps.len());
    for (i, step) in plan.steps.iter().enumerate() {
        let (pitch, free_from) = match i.checked_sub(1).and_then(|k| plan.steps.get(k)) {
            Some(prev) => (prev.transition.pitch_shift_semitones, prev.free_from_s),
            None => (0, plan.first_start_s),
        };
        let state = SetState {
            history: order[..=i].to_vec(),
            current_pitch: pitch,
            current_free_from_s: free_from,
            set_length: planner.len(),
            recent: plan.steps[i.saturating_sub(config.planner.variety.history())..i]
                .iter()
                .map(|s| dj_planner::RecentTechnique::of(&s.transition))
                .collect(),
            seed: dj_planner::seed_of(plan.first),
        };
        let (a, b) = (order[i], step.track);
        let options = planner.techniques(&state, b)?;
        let bpm = |id| planner.beat_period(id).map(|p| 60.0 / p.max(1e-9));
        let facts = PairFacts {
            both_full: full(planner.capability(a)) && full(planner.capability(b)),
            tempo_gap: bpm(a)
                .zip(bpm(b))
                .map(|(x, y)| tempo_gap(x, y, &config.planner.tempo)),
        };
        out.push(alternatives(step, &options, facts, &config.planner.tempo));
    }
    Ok(out)
}

#[allow(clippy::print_stdout)] // the summary is the command's output
pub(crate) fn run(args: AuditArgs) -> anyhow::Result<ExitCode> {
    if let Some(style) = args.style
        && !(0.0..=1.0).contains(&style)
    {
        anyhow::bail!("--style must be within 0..=1");
    }
    let config = load_config(args.common.config.as_deref())?;
    let mut library =
        crate::library::tracks(&args.dir, &args.common, args.workers, &config, false, None)?;
    // Vocal lines for S6 and S11: the fixtures' truth when asked, else what the stems or
    // Apple's analysis tell (AN-03, ST-06); songs without any stay unknown. The planner leaves
    // and enters around the same lines (TX-05).
    let vocals = if args.vocals_from_truth {
        let truth = truth_vocals(&library.paths)?;
        for t in &mut library.plan {
            t.vocal_lines = truth.get(&t.id).map(|l| l.as_slice().into());
        }
        truth
    } else {
        library.vocal_lines.clone()
    };
    let mut planner = Planner::new(library.plan.clone(), &config);
    planner.add_mashups(&library.mashups);
    let analyses: HashMap<TrackId, Arc<dj_core::analysis::TrackAnalysis>> = library
        .plan
        .iter()
        .filter_map(|t| t.analysis.clone().map(|a| (t.id, a)))
        .collect();
    let names: HashMap<TrackId, String> = library
        .plan
        .iter()
        .map(|t| (t.id, library.name(t.id)))
        .collect();
    let sr = config.engine.sample_rate_hz;
    let decoder = file_decoder().clone();
    let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
        let path = library
            .paths
            .get(&id)
            .ok_or_else(|| EngineError::Load(format!("no file for track {id}")))?;
        TrackBuffer::load(&decoder, path, sr).map(Arc::new)
    };
    let mut ids: Vec<TrackId> = library.plan.iter().map(|t| t.id).collect();
    ids.sort();
    // Stems where they are ready (the personal build, TX-06): planned with, auditioned and
    // audited as the live process plays them.
    let with_stems: std::collections::HashSet<TrackId> = library
        .plan
        .iter()
        .filter(|t| t.has_stems)
        .map(|t| t.id)
        .collect();
    let stems = if with_stems.is_empty() {
        None
    } else {
        let db = args
            .common
            .db
            .clone()
            .unwrap_or_else(crate::paths::default_db);
        let models = crate::paths::models_dir(args.common.models.clone());
        crate::library::StemSource::of(&config, &models, &db)
    };
    let (seeds, nested) = if args.seeds.is_empty() {
        (vec![args.seed], false)
    } else {
        (args.seeds.clone(), true)
    };
    let started = Instant::now();
    let mut all = Vec::new();
    let mut sets = Vec::new();
    let mut set_s = 0.0;
    let (mut audition_s, mut audition_renders) = (0.0f64, 0usize);
    for seed in &seeds {
        let first = if *seed == 0 {
            None
        } else {
            ids.get((*seed as usize - 1) % ids.len().max(1)).copied()
        };
        // Each transition auditioned before the next is planned (TX-04), as live.
        let (plan, auditions) = if config.planner.audition.enabled {
            let mut auditioner = dj_audit::audition::Auditioner::new(&config, &analyses, &vocals);
            if let Some(source) = stems.clone() {
                // Stem techniques are auditioned as they play (TX-06).
                auditioner = auditioner.with_stems(
                    Box::new(move |id, mix, spans| source.load(id, mix, spans, sr)),
                    with_stems.clone(),
                );
            }
            let (plan, outcomes) =
                dj_audit::audition::plan_set(&planner, first, &mut auditioner, &mut load)?;
            audition_s += outcomes.iter().map(|o| o.seconds).sum::<f64>();
            audition_renders += outcomes
                .iter()
                .map(|o| o.tried.iter().filter(|t| t.rendered.is_some()).count())
                .sum::<usize>();
            let notes = outcomes
                .iter()
                .map(dj_audit::audition::Outcome::note)
                .collect();
            (plan, notes)
        } else {
            (planner.plan_set(first, &[])?, Vec::new())
        };
        let compiled = compile(&planner, &plan, &config)?;
        let out = if nested {
            args.out.join(format!("seed-{seed}"))
        } else {
            args.out.clone()
        };
        std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
        let timeline = out.join("timeline.json");
        std::fs::write(&timeline, serde_json::to_string(&compiled.timeline)?)
            .with_context(|| format!("writing {}", timeline.display()))?;
        let clips = (!args.no_clips).then_some(out.as_path());
        let extras = dj_audit::AuditExtras {
            specs: plan.steps.iter().map(|s| s.transition.clone()).collect(),
            vocal_lines: vocals.clone(),
            style: args.style,
            stems: !with_stems.is_empty(),
            alternatives: alternatives(&planner, &plan, &config)?,
            auditions,
            with_stems: with_stems.clone(),
        };
        let mut stem_loader = stems.as_ref().map(|s| {
            move |id: TrackId, mix: &TrackBuffer, spans: &[(u64, u64)]| s.load(id, mix, spans, sr)
        });
        let audit = dj_audit::audit_with_stems(
            &config,
            &compiled,
            &analyses,
            &names,
            &mut load,
            stem_loader
                .as_mut()
                .map(|f| f as &mut dj_engine::StemLoader<'_>),
            clips,
            &extras,
        )?;
        let title = format!(
            "Transition audit: {} songs, seed {seed}{}",
            audit.tracks.len(),
            args.style
                .map(|s| format!(", style {s:.2}"))
                .unwrap_or_default()
        );
        dj_audit::report::write(&audit, &out, &title)?;
        if args.check_single {
            let mut worst = (0.0f32, 0.0f32, 0.0f32);
            for (i, t) in compiled.transitions.iter().enumerate() {
                let excerpt = dj_core::timeline::Timeline {
                    clips: compiled
                        .timeline
                        .clips
                        .iter()
                        .skip(i)
                        .take(2)
                        .cloned()
                        .collect(),
                    ..compiled.timeline.clone()
                };
                let one = dj_audit::score_transition(&config, &excerpt, t, &analyses, &mut load)?;
                let whole = &audit.transitions[i].scorecard;
                let one = &one.scorecard;
                worst.0 = worst.0.max((one.hole_lu - whole.hole_lu).abs());
                worst.1 = worst.1.max((one.jump_db - whole.jump_db).abs());
                worst.2 = worst
                    .2
                    .max((one.exit_lu - whole.exit_lu).abs())
                    .max((one.entry_lu - whole.entry_lu).abs());
            }
            println!(
                "single-transition check: hole {:.2} LU, jump {:.2} dB, exit/entry {:.2} LU",
                worst.0, worst.1, worst.2
            );
        }
        set_s += audit.mix.momentary.len() as f64 * dj_audit::meter::STEP_S;
        if nested {
            println!("seed {seed}: {}", out.join("report.html").display());
        }
        sets.push(audit.set);
        all.extend(audit.transitions);
    }
    let mut summary = dj_audit::report::summarize_transitions(&all);
    summary.sets = dj_audit::report::summarize_sets(&sets);
    if !with_stems.is_empty() {
        summary.mashup_map = Some(dj_audit::report::MashupMapSummary {
            songs: library.mashup_work.sides,
            entries: library.mashups.len(),
            songs_with_partner: ids
                .iter()
                .filter(|id| !planner.mashup_partners(**id).is_empty())
                .count(),
        });
    }
    summary.analysis = Some(dj_audit::library::summarize_analyses(
        analyses.values().map(AsRef::as_ref),
        &config.planner.confidence,
    ));
    if let Some(path) = &args.summary {
        std::fs::write(path, serde_json::to_string_pretty(&summary)?)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    print!("{}", dj_audit::report::summary_text(&summary));
    if library.mashup_work.sides > 0 {
        let w = &library.mashup_work;
        println!(
            "mashup map: {} ordered pairs computed in {:.1} s ({:.1} ms a pair), {} read",
            w.computed,
            w.seconds,
            1e3 * w.seconds / w.computed.max(1) as f64,
            w.read
        );
    }
    if audition_renders > 0 {
        println!(
            "audition: {audition_renders} renders in {audition_s:.1} s ({:.2} s a render)",
            audition_s / audition_renders as f64
        );
    }
    println!(
        "audited {:.0} min of set in {:.1} s{}",
        set_s / 60.0,
        started.elapsed().as_secs_f64(),
        if nested {
            String::new()
        } else {
            format!("; report: {}", args.out.join("report.html").display())
        }
    );
    Ok(ExitCode::SUCCESS)
}
