//! `dj analyze` (orchestrator) and `dj analyze-worker` (child process).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use anyhow::Context;
use clap::Args;
use dj_analysis::decode::file_decoder;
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
    /// Run the workers at background priority, as while a set plays; otherwise they run at
    /// utility priority (ADR 0037).
    #[arg(long)]
    pub(crate) background: bool,
    /// The live process's scheduler of heavy jobs, when analysis runs inside it (PF-07): the
    /// workers wait (stopped) while a job with more right of way runs, after an underrun and
    /// while memory is short.
    #[arg(skip)]
    pub(crate) jobs: Option<crate::jobs::Scheduler>,
    /// Told what was queued, once it is (PF-03): the live process starts a set on the first
    /// tracks and needs to know which are still to come.
    #[arg(skip)]
    pub(crate) queued: Option<std::sync::mpsc::Sender<Queued>>,
    /// Set to stop the run soon: its workers are stopped and the tracks they were on are
    /// queued again, without counting an attempt (another folder was chosen).
    #[arg(skip)]
    pub(crate) cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

/// What a run queued for analysis.
#[derive(Clone, Debug)]
pub(crate) struct Queued {
    /// The cache key analyses are stored under in this run.
    pub(crate) key: String,
    /// Tracks of the folder queued or running, in path order (the order they are analysed in).
    pub(crate) tracks: Vec<dj_core::ids::TrackId>,
}

/// `dj analyze-worker`.
#[derive(Debug, Args)]
pub(crate) struct WorkerArgs {
    #[command(flatten)]
    pub(crate) common: Common,
    /// Identifier the orchestrator tracks this worker by.
    #[arg(long)]
    pub(crate) worker_id: u32,
    /// Background priority (a set is playing) instead of utility.
    #[arg(long)]
    pub(crate) background: bool,
    /// Instead of claiming jobs: ask Apple's analysis (ST-06) for every track of this folder
    /// that has an analysis under the current setup and no answer stored yet, then leave.
    #[arg(long)]
    pub(crate) system_activity_for: Option<PathBuf>,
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
/// sample rate it ran at, [`MODEL_OUTPUT_VERSION`], and the decoder of the file when it is not
/// symphonia (the system's decoder changes with the system, ADR 0039; outputs stored before
/// keep their keys).
fn model_key(tracker: &str, config: &dj_core::config::Config, decoder: &str) -> String {
    let key = format!(
        "{tracker}@{}:v{MODEL_OUTPUT_VERSION}",
        config.analysis.sample_rate_hz
    );
    if decoder == dj_analysis::decode::SymphoniaDecoder::ID {
        key
    } else {
        format!("{key}:{decoder}")
    }
}

/// Most workers that may crash and be replaced in one run before giving up.
const MAX_RESTARTS: usize = 16;

/// A worker whose footprint is above this between tracks exits, and the supervisor starts a
/// fresh one: half the worker budget, so the next track's peak cannot carry the last one's.
const RECYCLE_ABOVE_BYTES: u64 = dj_core::config::WORKER_MEMORY_BYTES / 2;

#[allow(clippy::print_stdout)] // progress for the operator
pub(crate) fn run(args: AnalyzeArgs) -> anyhow::Result<ExitCode> {
    let config = load_config(args.common.config.as_deref())?;
    let db = args
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let models = crate::paths::models_dir(args.common.models.clone());
    let decoder = file_decoder().clone();
    let analyzer = Analyzer::new(config.analysis.clone(), Some(&models));
    let key = cache_key(&analyzer, &decoder)?;
    let mut lib = Library::open(&db).with_context(|| format!("opening {}", db.display()))?;
    // One analysis per library (GW-06): a second one would queue the first one's jobs again.
    let Some(_lock) = analysis_lock(&db, args.jobs.is_some(), args.cancel.as_deref())? else {
        return Ok(ExitCode::FAILURE);
    };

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
    if let Some(tx) = &args.queued {
        let tracks = lib
            .folder_tracks(&args.dir)?
            .into_iter()
            .filter(|t| {
                matches!(
                    t.job,
                    Some(dj_library::JobState::Queued | dj_library::JobState::Running)
                )
            })
            .map(|t| t.track_id)
            .collect();
        let _ = tx.send(Queued {
            key: key.key(),
            tracks,
        });
    }
    println!(
        "{} audio files, {} tracks ({} newly hashed); {} to analyze with {}",
        scan.files, scan.tracks, scan.hashed, queued, key.beat_tracker
    );

    let pending = lib.job_counts()?.queued;
    if pending > 0 {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        let workers = args
            .workers
            .unwrap_or_else(|| {
                config
                    .library
                    .workers_for(cores, crate::ffi::physical_memory())
            })
            .clamp(1, pending);
        supervise(
            &args.common,
            &db,
            Workers {
                count: workers,
                background: args.background,
                jobs: args.jobs.clone(),
                cancel: args.cancel.clone().unwrap_or_default(),
            },
            &mut lib,
            max_attempts,
            &key,
        )?;
    }

    backfill_system_activity(&args, &db, &mut lib, &key)?;

    let counts = lib.job_counts()?;
    // Counted in the database: the caller (`dj play`, `dj serve`) reads the analyses it needs
    // itself, so they are not read twice at every start (PF-06).
    let outcomes = lib.outcome_counts()?;
    println!(
        "library: {} analyzed, {} failed for good (playable with a plain crossfade), {} still queued",
        outcomes.complete, outcomes.failed, counts.queued
    );
    if let Some(dir) = &args.report {
        crate::report::write(&lib.tracks()?, dir, &config, &models)?;
        println!("report written to {}", dir.display());
    }
    Ok(if counts.queued > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// The file whose lock says a process is analysing the library at `db`.
fn lock_path(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push(".analysis.lock");
    PathBuf::from(name)
}

/// Takes the library's analysis lock (an advisory lock on a file beside the database, held
/// until the returned file is dropped, and released by the system if the process dies). Held
/// by another process: the live process (`wait`) waits for it, giving up with `None` when
/// `cancel` is set; `dj analyze` and the commands built on it stop with a message that says
/// which process holds it.
fn analysis_lock(
    db: &Path,
    wait: bool,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> anyhow::Result<Option<std::fs::File>> {
    use std::io::{Read, Seek, Write};
    let path = lock_path(db);
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    let mut told = false;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) => {
                let mut holder = String::new();
                let _ = file.read_to_string(&mut holder);
                let _ = file.rewind();
                let holder = holder.trim();
                let who = if holder.is_empty() {
                    "another dj process".to_owned()
                } else {
                    format!("another dj process (pid {holder})")
                };
                if !wait {
                    anyhow::bail!(
                        "{who} is analysing the library {}; wait for it to finish, or stop it",
                        db.display()
                    );
                }
                if !told {
                    tracing::warn!("{who} is analysing the library; waiting for it");
                    told = true;
                }
                if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Acquire)) {
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("locking {}", path.display()));
            }
        }
    }
    file.set_len(0)?;
    write!(file, "{}", std::process::id())?;
    file.flush()?;
    Ok(Some(file))
}

/// How many workers, at which priority, and under which scheduler.
struct Workers {
    count: usize,
    /// Background priority (a set is playing), else utility.
    background: bool,
    /// The live process's scheduler, if any.
    jobs: Option<crate::jobs::Scheduler>,
    /// Stop soon (see [`AnalyzeArgs::cancel`]).
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// Threads for each worker's model runtime: the performance cores shared among the workers,
/// at least one. The runtime (rten) otherwise starts a pool as wide as the performance cores
/// in every worker, and several workers then spend their time yielding to each other.
fn model_threads(performance_cores: usize, workers: usize) -> usize {
    (performance_cores / workers.max(1)).max(1)
}

/// The variable the model runtime reads its thread count from (rten 0.24,
/// `threading.rs`: `RTEN_NUM_THREADS`, else the performance cores). It does not read
/// `RAYON_NUM_THREADS`, which earlier builds set to no effect.
const MODEL_THREADS_VAR: &str = "RTEN_NUM_THREADS";

/// Runs `workers.count` child processes until the queue is empty, replacing crashed ones.
#[allow(clippy::print_stdout)]
fn supervise(
    common: &Common,
    db: &Path,
    workers: Workers,
    lib: &mut Library,
    max_attempts: u32,
    key: &CacheKeyParts,
) -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("locating the dj executable")?;
    let threads = model_threads(crate::ffi::performance_cores(), workers.count);
    // Worker ids start again at 1 in every run: no one is retired from an earlier one.
    lib.retire_workers(&[])?;
    let jobs = workers.jobs.clone();
    // A set playing: one worker at background priority (ADR 0037). It can start while this
    // runs (PF-03: the set starts on the first tracks).
    let playing = || {
        jobs.as_ref()
            .map_or(workers.background, crate::jobs::Scheduler::is_playing)
    };
    // In the live process, analysis is one heavy job among others: it starts when the
    // scheduler admits it, and its workers are stopped while it is not admitted.
    let ticket = workers
        .jobs
        .as_ref()
        .map(|j| j.register(crate::jobs::JobKind::Analysis));
    let cancel = std::sync::Arc::clone(&workers.cancel);
    let cancelled = || cancel.load(std::sync::atomic::Ordering::Acquire);
    if let Some(t) = &ticket
        && !t.checkpoint_unless(&cancel)
    {
        return Ok(());
    }
    let mut paused = false;
    let count = workers.count;
    let spawn = |id: u32, background: bool| -> anyhow::Result<Child> {
        let mut cmd = Command::new(&exe);
        cmd.env(MODEL_THREADS_VAR, threads.to_string());
        // Apple's allocator keeps freed memory for reuse by default: a worker's resident size
        // then grows to the sum of every stage's peak, about 900 MB for a 15-minute track. In
        // its space-efficient mode it gives freed pages back, and the worker's peak is the
        // largest stage's (under 700 MB), at the same speed (measured in PF-02, ADR 0037).
        // Read by libmalloc when the process starts; ignored where it is not known.
        cmd.env("MallocSpaceEfficient", "1");
        cmd.arg("analyze-worker");
        if background {
            cmd.arg("--background");
        }
        cmd.arg("--db")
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
    let mut was_playing = playing();
    for _ in 0..if was_playing { 1 } else { count } {
        children.push((next_id, spawn(next_id, was_playing)?));
        next_id += 1;
    }
    let mut restarts = 0;
    let started = Instant::now();
    let mut last_report = Instant::now();
    loop {
        if cancelled() {
            for (_, child) in &mut children {
                crate::ffi::pause_process(child.id(), false);
                let _ = child.kill();
                let _ = child.wait();
            }
            lib.release_running()?;
            return Ok(());
        }
        let mut exited = Vec::new();
        let mut crashed = 0;
        for (i, (id, child)) in children.iter_mut().enumerate() {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    tracing::warn!("analysis worker {id} exited with {status}");
                    crashed += 1;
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
        // A worker that left with success between tracks (to give back memory) is replaced
        // without counting against the restarts; one that crashed counts.
        restarts += crashed;
        let admitted = ticket.as_ref().is_none_or(crate::jobs::Ticket::may_run);
        if admitted == paused {
            for (_, child) in &children {
                crate::ffi::pause_process(child.id(), !admitted);
            }
            paused = !admitted;
        }
        let now_playing = playing();
        if now_playing && !was_playing {
            // A set started: every worker drops to background priority at once, and all but
            // one leave after the track they are on (their tracks are not lost).
            for (_, child) in &children {
                crate::ffi::background_process(child.id());
            }
            let retire: Vec<u32> = children.iter().skip(1).map(|(id, _)| *id).collect();
            lib.retire_workers(&retire)?;
        }
        was_playing = now_playing;
        let target = if now_playing { 1 } else { count };
        let counts = lib.job_counts()?;
        while admitted && counts.queued > 0 && children.len() < target && restarts < MAX_RESTARTS {
            children.push((next_id, spawn(next_id, now_playing)?));
            next_id += 1;
        }
        // Not admitted, with tracks left: wait for the scheduler rather than give up.
        if children.is_empty() && (admitted || counts.queued == 0) {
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
    // Background while a set plays: throttled, it can never compete with audio. Otherwise
    // utility: background is about four times slower, which made a cold start take minutes.
    if args.background {
        if !crate::ffi::enter_background_priority() {
            tracing::debug!("could not enter background priority");
        }
    } else if !crate::ffi::enter_utility_priority() {
        tracing::debug!("could not enter utility priority");
    }
    let config = load_config(args.common.config.as_deref())?;
    let db = args
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let models = crate::paths::models_dir(args.common.models.clone());
    let decoder = file_decoder().clone();
    let mut analyzer = Analyzer::new(config.analysis.clone(), Some(&models));
    let key = cache_key(&analyzer, &decoder)?;
    let mut lib = Library::open(&db)?;
    if let Some(dir) = &args.system_activity_for {
        for (track, path) in lacking_system_activity(&lib, dir, &key.key())? {
            system_activity(&mut lib, &config, track, &path)?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    while let Some(job) = lib.claim_job(args.worker_id)? {
        if job.cache_key != key.key() {
            // Queued under a different setup (another run changed config or models).
            lib.fail_job(&job, "analysis setup changed while queued", 1, &key)?;
            continue;
        }
        // The beat model's earlier output on this audio, if any: an analysis change elsewhere
        // need not run the model again.
        let file_decoder = decoder.decoder_id_for(&job.path).to_owned();
        let model = model_key(&key.beat_tracker, &config, &file_decoder);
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
                    lib.store_model_output(
                        job.track_id,
                        &model_key(&tracker, &config, &file_decoder),
                        &json,
                    )?;
                }
                lib.complete_job(&job, &AnalysisOutcome::Complete(Box::new(analysis)))?;
                system_activity(&mut lib, &config, job.track_id, &job.path)?;
            }
            Ok(Err(e)) => {
                tracing::warn!("{}: {e}", job.path.display());
                // A protected file never decodes: it fails for good at once, saying why.
                let attempts = if matches!(
                    e,
                    dj_analysis::AnalysisError::Decode(dj_core::decode::DecodeError::Protected)
                ) {
                    1
                } else {
                    config.library.max_attempts
                };
                lib.fail_job(&job, &e.to_string(), attempts, &key)?;
            }
            Err(_) => {
                tracing::error!("{}: analysis panicked", job.path.display());
                lib.fail_job(&job, "analysis panicked", config.library.max_attempts, &key)?;
            }
        }
        // A worker still holding more than half its budget between tracks (memory the
        // allocator kept) leaves, and the supervisor starts a fresh one for the next track, so
        // one track's peak never carries into the next's (ADR 0037).
        if crate::ffi::process_usage(std::process::id())
            .is_some_and(|u| u.footprint_bytes > RECYCLE_ABOVE_BYTES)
        {
            return Ok(ExitCode::SUCCESS);
        }
        // Asked to leave: a set started, and one worker is enough beside it (PF-03).
        if lib.is_retired(args.worker_id)? {
            return Ok(ExitCode::SUCCESS);
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Asks Apple's Music Understanding framework for a track's instrument activity and stores it
/// (ST-06), once per track: a library keeps the answer it first got, whatever the OS does
/// later. Where the framework is absent, or the setting is off, nothing happens; a file the
/// framework refuses is logged and keeps our own split.
fn system_activity(
    lib: &mut Library,
    config: &Config,
    track: dj_core::ids::TrackId,
    path: &Path,
) -> anyhow::Result<()> {
    use dj_core::stems::SYSTEM_ACTIVITY_SOURCE;
    if !config.analysis.stems.system_activity
        || !crate::ffi::music_understanding::available()
        || lib.has_system_activity(track, SYSTEM_ACTIVITY_SOURCE)?
    {
        return Ok(());
    }
    match crate::ffi::music_understanding::instrument_activity(path) {
        Ok(frames) => lib.store_system_activity(track, &frames)?,
        Err(e) => tracing::info!("{}: Apple's music analysis {e}", path.display()),
    }
    Ok(())
}

/// The tracks of `dir` analysed under `key`, with no job pending, that have no answer from
/// Apple's analysis stored yet (path order).
fn lacking_system_activity(
    lib: &Library,
    dir: &Path,
    key: &str,
) -> anyhow::Result<Vec<(dj_core::ids::TrackId, PathBuf)>> {
    let mut out = Vec::new();
    for t in lib.folder_tracks(dir)? {
        if t.job.is_none()
            && t.cache_key.as_deref() == Some(key)
            && !lib.has_system_activity(t.track_id, dj_core::stems::SYSTEM_ACTIVITY_SOURCE)?
        {
            out.push((t.track_id, t.path));
        }
    }
    Ok(out)
}

/// After the jobs: tracks analysed earlier (cache hits) that have no answer from Apple's
/// analysis get one, from one worker process (a fault in the framework cannot reach the
/// caller, which may be playing a set). Nothing happens where the framework is absent or the
/// setting is off.
fn backfill_system_activity(
    args: &AnalyzeArgs,
    db: &Path,
    lib: &mut Library,
    key: &CacheKeyParts,
) -> anyhow::Result<()> {
    let config = load_config(args.common.config.as_deref())?;
    if !config.analysis.stems.system_activity
        || !crate::ffi::music_understanding::available()
        || lacking_system_activity(lib, &args.dir, &key.key())?.is_empty()
    {
        return Ok(());
    }
    let background = args
        .jobs
        .as_ref()
        .map_or(args.background, crate::jobs::Scheduler::is_playing);
    let mut cmd = Command::new(std::env::current_exe().context("locating the dj executable")?);
    cmd.arg("analyze-worker")
        .arg("--worker-id")
        .arg("0")
        .arg("--db")
        .arg(db)
        .arg("--system-activity-for")
        .arg(&args.dir)
        .stdin(Stdio::null());
    if background {
        cmd.arg("--background");
    }
    if let Some(c) = &args.common.config {
        cmd.arg("--config").arg(c);
    }
    if let Some(m) = &args.common.models {
        cmd.arg("--models").arg(m);
    }
    let mut child = cmd.spawn().context("starting Apple's music analysis")?;
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                tracing::warn!("Apple's music analysis exited with {status}");
            }
            return Ok(());
        }
        if args
            .cancel
            .as_ref()
            .is_some_and(|c| c.load(std::sync::atomic::Ordering::Acquire))
        {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
