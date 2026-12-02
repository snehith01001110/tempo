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
use dj_analysis::decode::SymphoniaDecoder;
use dj_core::ids::TrackId;
use dj_engine::{EngineError, TrackBuffer};
use dj_planner::{Planner, compile};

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
}

#[allow(clippy::print_stdout)] // the summary is the command's output
pub(crate) fn run(args: AuditArgs) -> anyhow::Result<ExitCode> {
    if let Some(style) = args.style
        && !(0.0..=1.0).contains(&style)
    {
        anyhow::bail!("--style must be within 0..=1");
    }
    let config = load_config(args.common.config.as_deref())?;
    let library = crate::library::tracks(&args.dir, &args.common, args.workers, &config)?;
    let planner = Planner::new(library.plan.clone(), &config);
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
    let decoder = SymphoniaDecoder;
    let mut load = |id: TrackId| -> Result<TrackBuffer, EngineError> {
        let path = library
            .paths
            .get(&id)
            .ok_or_else(|| EngineError::Load(format!("no file for track {id}")))?;
        TrackBuffer::load(&decoder, path, sr)
    };
    let mut ids: Vec<TrackId> = library.plan.iter().map(|t| t.id).collect();
    ids.sort();
    let (seeds, nested) = if args.seeds.is_empty() {
        (vec![args.seed], false)
    } else {
        (args.seeds.clone(), true)
    };
    let started = Instant::now();
    let mut all = Vec::new();
    let mut set_s = 0.0;
    for seed in &seeds {
        let first = if *seed == 0 {
            None
        } else {
            ids.get((*seed as usize - 1) % ids.len().max(1)).copied()
        };
        let plan = planner.plan_set(first, &[])?;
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
        let audit = dj_audit::audit(&config, &compiled, &analyses, &names, &mut load, clips)?;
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
        all.extend(audit.transitions);
    }
    let mut summary = dj_audit::report::summarize_transitions(&all);
    summary.analysis = Some(dj_audit::library::summarize_analyses(
        analyses.values().map(AsRef::as_ref),
        &config.planner.confidence,
    ));
    if let Some(path) = &args.summary {
        std::fs::write(path, serde_json::to_string_pretty(&summary)?)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    print!("{}", dj_audit::report::summary_text(&summary));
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
