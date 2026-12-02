//! `dj analyze` (orchestrator) and `dj analyze-worker` (child process).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use anyhow::Context;
use clap::Args;
use dj_analysis::decode::SymphoniaDecoder;
use dj_analysis::{ANALYZER_VERSION, Analyzer};
use dj_core::analysis::AnalysisOutcome;
use dj_core::config::Config;
use dj_core::decode::Decoder;
use dj_library::{CacheKeyParts, Library};

/// Arguments shared by the orchestrator and the worker.
#[derive(Debug, Clone, Args)]
pub(crate) struct Common {
    /// Library database (default: $DJ_HOME/library.sqlite).
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// Configuration file (TOML). Defaults apply to anything it leaves out.
    #[arg(long)]
    pub(crate) config: Option<PathBuf>,
    /// Model directory (default: $DJ_MODELS_DIR, else $DJ_HOME/models).
    #[arg(long)]
    pub(crate) models: Option<PathBuf>,
}

/// `dj analyze`.
#[derive(Debug, Args)]
pub(crate) struct AnalyzeArgs {
    /// Folder of audio files.
    pub(crate) dir: PathBuf,
    #[command(flatten)]
    pub(crate) common: Common,
    /// Worker processes (default: from config, 0 there means half the cores).
    #[arg(long)]
    pub(crate) workers: Option<usize>,
    /// Also write a report (markdown, JSON and click-overlay WAVs) to this folder.
    #[arg(long)]
    pub(crate) report: Option<PathBuf>,
}

/// `dj analyze-worker`.
#[derive(Debug, Args)]
pub(crate) struct WorkerArgs {
    #[command(flatten)]
    pub(crate) common: Common,
    /// Identifier the orchestrator tracks this worker by.
    #[arg(long)]
    pub(crate) worker_id: u32,
}

/// Loads the configuration file, or the defaults.
pub(crate) fn load_config(path: Option<&Path>) -> anyhow::Result<Config> {
    match path {
        Some(p) => {
            let text =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            Config::from_toml_str(&text).with_context(|| format!("loading {}", p.display()))
        }
        None => Ok(Config::default()),
    }
}

/// Everything that identifies the current analysis setup.
pub(crate) fn cache_key(
    analyzer: &Analyzer,
    decoder: &dyn Decoder,
) -> anyhow::Result<CacheKeyParts> {
    Ok(CacheKeyParts {
        analyzer_version: ANALYZER_VERSION,
        config_fingerprint: analyzer.config().fingerprint()?,
        decoder: decoder.id().to_owned(),
        beat_tracker: analyzer.beat_tracker_id(),
        key_detector: analyzer.key_detector_id(),
    })
}

/// Version of how raw beat-model output is produced from a file (decoding, the mono mix,
/// resampling). Bump it when that changes, so cached outputs are not reused.
const MODEL_OUTPUT_VERSION: u32 = 1;

/// The key a beat model's cached output is stored under: the model's identity, the analysis
/// sample rate it ran at, and [`MODEL_OUTPUT_VERSION`].
fn model_key(tracker: &str, config: &dj_core::config::Config) -> String {
    format!(
        "{tracker}@{}:v{MODEL_OUTPUT_VERSION}",
        config.analysis.sample_rate_hz
    )
}

/// Most workers that may crash and be replaced in one run before giving up.
const MAX_RESTARTS: usize = 16;

#[allow(clippy::print_stdout)] // progress for the operator
pub(crate) fn run(args: AnalyzeArgs) -> anyhow::Result<ExitCode> {
    let config = load_config(args.common.config.as_deref())?;
    let db = args
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let models = crate::paths::models_dir(args.common.models.clone());
    let decoder = SymphoniaDecoder;
    let analyzer = Analyzer::new(config.analysis.clone(), Some(&models));
    let key = cache_key(&analyzer, &decoder)?;
    let mut lib = Library::open(&db).with_context(|| format!("opening {}", db.display()))?;

    let accept = |p: &Path| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| decoder.handles_extension(&e.to_ascii_lowercase()))
    };
    let scan = lib
        .scan(&args.dir, &accept)
        .with_context(|| format!("scanning {}", args.dir.display()))?;
    let max_attempts = config.library.max_attempts;
    // Jobs left running by a previous run that died are recovered first.
    lib.recover_orphans(&[], max_attempts, &key)?;
    let queued = lib.enqueue_stale(&key, &args.dir)?;
    println!(
        "{} audio files, {} tracks ({} newly hashed); {} to analyze with {}",
        scan.files, scan.tracks, scan.hashed, queued, key.beat_tracker
    );

    let pending = lib.job_counts()?.queued;
    if pending > 0 {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        let workers = args
            .workers
            .unwrap_or_else(|| config.library.workers_for(cores))
            .clamp(1, pending);
        supervise(&args.common, &db, workers, &mut lib, max_attempts, &key)?;
    }

    let counts = lib.job_counts()?;
    let rows = lib.tracks()?;
    let complete = rows
        .iter()
        .filter(|r| matches!(r.outcome, Some(AnalysisOutcome::Complete(_))))
        .count();
    let failed = rows
        .iter()
        .filter(|r| matches!(r.outcome, Some(AnalysisOutcome::Failed(_))))
        .count();
    println!(
        "library: {complete} analyzed, {failed} failed for good (playable with a plain crossfade), {} still queued",
        counts.queued
    );
    if let Some(dir) = &args.report {
        crate::report::write(&rows, dir, &config, &models)?;
        println!("report written to {}", dir.display());
    }
    Ok(if counts.queued > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// Runs `workers` child processes until the queue is empty, replacing crashed ones.
#[allow(clippy::print_stdout)]
fn supervise(
    common: &Common,
    db: &Path,
    workers: usize,
    lib: &mut Library,
    max_attempts: u32,
    key: &CacheKeyParts,
) -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("locating the dj executable")?;
    // Each worker's model runtime would start a thread pool as wide as the machine: with
    // several workers that is several times more threads than cores, and they spend most of
    // their time yielding to each other. Each worker gets its share of the cores.
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let threads = (cores / workers.max(1)).max(1);
    let spawn = |id: u32| -> anyhow::Result<Child> {
        let mut cmd = Command::new(&exe);
        cmd.env("RAYON_NUM_THREADS", threads.to_string());
        cmd.arg("analyze-worker")
            .arg("--db")
            .arg(db)
            .arg("--worker-id")
            .arg(id.to_string())
            .stdin(Stdio::null());
        if let Some(c) = &common.config {
            cmd.arg("--config").arg(c);
        }
        if let Some(m) = &common.models {
            cmd.arg("--models").arg(m);
        }
        cmd.spawn().context("starting an analysis worker")
    };
    let mut next_id = 1u32;
    let mut children: Vec<(u32, Child)> = Vec::new();
    for _ in 0..workers {
        children.push((next_id, spawn(next_id)?));
        next_id += 1;
    }
    let mut restarts = 0;
    let started = Instant::now();
    let mut last_report = Instant::now();
    loop {
        let mut exited = Vec::new();
        for (i, (id, child)) in children.iter_mut().enumerate() {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    tracing::warn!("analysis worker {id} exited with {status}");
                }
                exited.push(i);
            }
        }
        let died_unexpectedly = !exited.is_empty();
        for i in exited.into_iter().rev() {
            children.remove(i);
        }
        let live: Vec<u32> = children.iter().map(|(id, _)| *id).collect();
        if died_unexpectedly {
            lib.recover_orphans(&live, max_attempts, key)?;
        }
        let counts = lib.job_counts()?;
        if counts.queued > 0 && children.len() < workers && restarts < MAX_RESTARTS {
            children.push((next_id, spawn(next_id)?));
            next_id += 1;
            restarts += 1;
        }
        if children.is_empty() {
            break;
        }
        if last_report.elapsed() >= Duration::from_secs(5) {
            println!(
                "  {:>5.0} s: {} queued, {} running",
                started.elapsed().as_secs_f64(),
                counts.queued,
                counts.running
            );
            last_report = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// The worker: claims jobs until none are left.
pub(crate) fn run_worker(args: WorkerArgs) -> anyhow::Result<ExitCode> {
    if !crate::ffi::enter_background_priority() {
        tracing::debug!("could not enter background priority");
    }
    let config = load_config(args.common.config.as_deref())?;
    let db = args
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let models = crate::paths::models_dir(args.common.models.clone());
    let decoder = SymphoniaDecoder;
    let mut analyzer = Analyzer::new(config.analysis.clone(), Some(&models));
    let key = cache_key(&analyzer, &decoder)?;
    let mut lib = Library::open(&db)?;
    while let Some(job) = lib.claim_job(args.worker_id)? {
        if job.cache_key != key.key() {
            // Queued under a different setup (another run changed config or models).
            lib.fail_job(&job, "analysis setup changed while queued", 1, &key)?;
            continue;
        }
        // The beat model's earlier output on this audio, if any: an analysis change elsewhere
        // need not run the model again.
        let model = model_key(&key.beat_tracker, &config);
        if let Some(raw) = lib
            .model_output(job.track_id, &model)?
            .and_then(|json| serde_json::from_str(&json).ok())
        {
            analyzer.use_cached_beats(key.beat_tracker.clone(), raw);
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            analyzer.analyze_file(&decoder, &job.path, job.track_id)
        }));
        match result {
            Ok(Ok((analysis, diagnostics))) => {
                if let Some((tracker, raw)) = diagnostics.model_beats
                    && let Ok(json) = serde_json::to_string(&raw)
                {
                    lib.store_model_output(job.track_id, &model_key(&tracker, &config), &json)?;
                }
                lib.complete_job(&job, &AnalysisOutcome::Complete(Box::new(analysis)))?;
            }
            Ok(Err(e)) => {
                tracing::warn!("{}: {e}", job.path.display());
                lib.fail_job(&job, &e.to_string(), config.library.max_attempts, &key)?;
            }
            Err(_) => {
                tracing::error!("{}: analysis panicked", job.path.display());
                lib.fail_job(&job, "analysis panicked", config.library.max_attempts, &key)?;
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
