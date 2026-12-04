//! `dj feedback`: turn transition records, ratings and signals (ADR 0027) into numbers.
//!
//! - `measure`: score the played transitions the live process did not measure (FB-05).
//! - `report`: approval, reasons, measurements against verdicts, blind spots (FB-06).
//! - `replay`: plan every rated situation again with this build (FB-07).

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Context;
use clap::{Args, Subcommand};
use dj_analysis::decode::file_decoder;
use dj_core::ids::TrackId;
use dj_engine::{EngineError, TrackBuffer};
use dj_planner::PlacedTransition;
use dj_server::feedback::FeedbackLine;
use dj_server::record::{TRANSITIONS_FILE, TransitionRecord};
use dj_server::signals::{SIGNALS_FILE, SignalLine};
use dj_server::{RaterKind, Verdict};

use crate::analyze::{Common, load_config};
use crate::measure::MeasuredLine;

/// `dj feedback`.
#[derive(Debug, Args)]
pub(crate) struct FeedbackArgs {
    #[command(subcommand)]
    pub(crate) command: FeedbackCommand,
}

/// What `dj feedback` does.
#[derive(Debug, Subcommand)]
pub(crate) enum FeedbackCommand {
    /// Measure the played transitions that have no measurement yet.
    Measure(MeasureArgs),
    /// Write the feedback report: approval, reasons, measurements against verdicts.
    Report(crate::report_feedback::ReportArgs),
    /// Plan every rated situation again with this build and compare (the benchmark).
    Replay(crate::replay::ReplayArgs),
}

/// `dj feedback measure`.
#[derive(Debug, Args)]
pub(crate) struct MeasureArgs {
    /// The folder the set was played from.
    pub(crate) dir: PathBuf,
    #[command(flatten)]
    pub(crate) common: Common,
    /// Where the set's records are (default: $DJ_HOME).
    #[arg(long)]
    pub(crate) state_dir: Option<PathBuf>,
    /// Analysis worker processes (default: from config).
    #[arg(long)]
    pub(crate) workers: Option<usize>,
}

pub(crate) fn run(args: FeedbackArgs) -> anyhow::Result<ExitCode> {
    match args.command {
        FeedbackCommand::Measure(a) => measure(a),
        FeedbackCommand::Report(a) => crate::report_feedback::run(a),
        FeedbackCommand::Replay(a) => crate::replay::run(a),
    }
}

/// Everything the state directory says about transitions.
#[derive(Debug, Default)]
pub(crate) struct Log {
    /// Records, in the order written.
    pub(crate) records: Vec<TransitionRecord>,
    /// The latest measurement of each transition, by id.
    pub(crate) measured: HashMap<String, MeasuredLine>,
    /// The latest rating of each transition by each kind of rater: `(id, kind)`.
    pub(crate) ratings: HashMap<(String, RaterKind), FeedbackLine>,
    /// Every signal, in order.
    pub(crate) signals: Vec<SignalLine>,
    /// Lines that could not be read.
    pub(crate) unreadable: usize,
}

impl Log {
    /// Reads `transitions.jsonl`, `feedback.jsonl` and `signals.jsonl` from `dir` (missing files
    /// are empty).
    pub(crate) fn read(dir: &Path) -> anyhow::Result<Self> {
        let mut log = Log::default();
        for line in lines(&dir.join(TRANSITIONS_FILE))? {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                log.unreadable += 1;
                continue;
            };
            match v.get("kind").and_then(|k| k.as_str()) {
                Some("transition") => match serde_json::from_value(v) {
                    Ok(r) => log.records.push(r),
                    Err(_) => log.unreadable += 1,
                },
                Some("measured") => match serde_json::from_value::<MeasuredLine>(v) {
                    Ok(m) => {
                        log.measured.insert(m.id.clone(), m);
                    }
                    Err(_) => log.unreadable += 1,
                },
                _ => log.unreadable += 1,
            }
        }
        for line in lines(&dir.join(dj_server::feedback::FEEDBACK_FILE))? {
            match serde_json::from_str::<FeedbackLine>(&line) {
                Ok(f) => {
                    log.ratings.insert((f.transition.clone(), f.rater.kind), f);
                }
                Err(_) => log.unreadable += 1,
            }
        }
        for line in lines(&dir.join(SIGNALS_FILE))? {
            match serde_json::from_str::<SignalLine>(&line) {
                Ok(s) => log.signals.push(s),
                Err(_) => log.unreadable += 1,
            }
        }
        Ok(log)
    }
}

impl Log {
    /// The host's rating of a transition.
    pub(crate) fn host_rating(&self, id: &str) -> Option<&FeedbackLine> {
        self.ratings.get(&(id.to_owned(), RaterKind::Host))
    }

    /// Host-rated records, with their rating, in the order played.
    pub(crate) fn rated(&self) -> impl Iterator<Item = (&TransitionRecord, &FeedbackLine)> {
        self.records
            .iter()
            .filter_map(|r| self.host_rating(&r.id).map(|f| (r, f)))
    }
}

/// Whether a rating's verdict is up.
pub(crate) fn is_up(f: &FeedbackLine) -> bool {
    f.verdict == Verdict::Up
}

/// Non-empty lines of a file; none when it does not exist.
fn lines(path: &Path) -> anyhow::Result<Vec<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// The state directory: `--state-dir`, else `$DJ_HOME`.
pub(crate) fn state_dir(arg: Option<&Path>) -> PathBuf {
    arg.map_or_else(crate::paths::dj_home, Path::to_path_buf)
}

/// The placed transition a record describes.
pub(crate) fn placed(r: &TransitionRecord) -> PlacedTransition {
    PlacedTransition {
        template: r.spec.template,
        from: r.spec.outgoing,
        to: r.spec.incoming,
        start_s: r.start_s,
        pivot_s: r.pivot_s,
        outgoing_end_s: r.outgoing_end_s,
        end_s: r.end_s,
        predicted: r.predicted.map(|p| (p.hole_lu, p.jump_db)),
        predicted_bass_clash_beats: None,
        declares: r.spec.declarations(),
        clips: r.roles().into_iter().enumerate().collect(),
    }
}

#[allow(clippy::print_stdout)]
fn measure(args: MeasureArgs) -> anyhow::Result<ExitCode> {
    let config = load_config(args.common.config.as_deref())?;
    let dir = state_dir(args.state_dir.as_deref());
    let log = Log::read(&dir)?;
    let todo: Vec<&TransitionRecord> = log
        .records
        .iter()
        .filter(|r| !log.measured.contains_key(&r.id))
        .collect();
    if todo.is_empty() {
        println!("every recorded transition is measured");
        return Ok(ExitCode::SUCCESS);
    }
    let library =
        crate::library::tracks(&args.dir, &args.common, args.workers, &config, false, None)?;
    let analyses: HashMap<TrackId, Arc<dj_core::analysis::TrackAnalysis>> = library
        .plan
        .iter()
        .filter_map(|t| t.analysis.clone().map(|a| (t.id, a)))
        .collect();
    let sr = config.engine.sample_rate_hz;
    let decoder = file_decoder().clone();
    let mut cache: HashMap<TrackId, Arc<TrackBuffer>> = HashMap::new();
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(TRANSITIONS_FILE))?;
    let (mut done, mut missing) = (0, 0);
    for r in todo {
        let ids = [r.spec.outgoing, r.spec.incoming];
        if ids.iter().any(|id| !library.paths.contains_key(id)) {
            missing += 1;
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
        let measured =
            dj_audit::score_transition(&config, &r.timeline, &placed(r), &analyses, &mut load)?;
        let line = MeasuredLine {
            kind: "measured".into(),
            id: r.id.clone(),
            recipe: r.recipe.clone(),
            at_unix_ms: dj_server::record::unix_ms(),
            passed: measured.scorecard.failures.is_empty(),
            measured,
        };
        writeln!(out, "{}", serde_json::to_string(&line)?)?;
        done += 1;
    }
    println!(
        "measured {done} transitions{}",
        if missing > 0 {
            format!("; {missing} name songs not in this folder")
        } else {
            String::new()
        }
    );
    Ok(ExitCode::SUCCESS)
}
