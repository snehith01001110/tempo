//! `dj render`: a timeline file, or an automatic set through a folder, into a WAV file.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, bail};
use clap::{ArgGroup, Args};
use dj_analysis::decode::SymphoniaDecoder;
use dj_core::analysis::AnalysisOutcome;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::timeline::{Timeline, TimelineLimits};
use dj_engine::{EngineError, TrackBuffer, WavSink, render_windowed, timeline_length};
use dj_library::Library;
use dj_planner::{Compiled, PlanTrack, Planner, compile};

use crate::analyze::{AnalyzeArgs, Common, load_config};

/// `dj render`.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("source").required(true).args(["timeline", "auto"])))]
pub(crate) struct RenderArgs {
    /// Timeline JSON to render (format: schemas/timeline.schema.json).
    #[arg(long)]
    pub(crate) timeline: Option<PathBuf>,
    /// Analyze this folder where needed, plan a set through every track in it, and render it.
    #[arg(long)]
    pub(crate) auto: Option<PathBuf>,
    /// Output file: 32-bit float stereo WAV at the engine sample rate.
    pub(crate) output: PathBuf,
    #[command(flatten)]
    pub(crate) common: Common,
    /// Analysis worker processes for --auto (default: from config).
    #[arg(long)]
    pub(crate) workers: Option<usize>,
    /// Also write the set list (tracks and transitions with output times) as JSON.
    #[arg(long)]
    pub(crate) set_list: Option<PathBuf>,
    /// Also write the planned timeline (with file paths, so `--timeline` can render it again).
    #[arg(long)]
    pub(crate) save_timeline: Option<PathBuf>,
    /// Seconds rendered after the last clip ends, so effect tails finish.
    #[arg(long, default_value_t = 2.0)]
    pub(crate) tail: f64,
}

#[allow(clippy::print_stdout)] // the summary is the command's output
pub(crate) fn run(args: RenderArgs) -> anyhow::Result<ExitCode> {
    if !(0.0..=600.0).contains(&args.tail) {
        bail!("--tail must be within 0..=600 seconds");
    }
    let config = load_config(args.common.config.as_deref())?;
    let (timeline, paths) = match (&args.timeline, &args.auto) {
        (Some(path), _) => from_file(path, &config, args.common.db.as_deref())?,
        (None, Some(dir)) => {
            let (compiled, paths) = auto(dir, &args, &config)?;
            print_set(&compiled, &paths);
            if let Some(out) = &args.set_list {
                write_set_list(out, &compiled, &paths)?;
            }
            let mut timeline = compiled.timeline;
            if let Some(out) = &args.save_timeline {
                for clip in &mut timeline.clips {
                    clip.media.path = paths
                        .get(&clip.media.track_id)
                        .map(|p| p.display().to_string());
                }
                std::fs::write(out, timeline.to_json()?)
                    .with_context(|| format!("writing {}", out.display()))?;
            }
            (timeline, paths)
        }
        (None, None) => bail!("give --timeline or --auto"),
    };
    let frames = timeline_length(&timeline, args.tail);
    let sr = config.engine.sample_rate_hz;
    let started = Instant::now();
    let mut sink = WavSink::create(&args.output, sr)?;
    let decoder = SymphoniaDecoder;
    let mut load = |id: TrackId| -> Result<TrackBuffer, EngineError> {
        let path = paths
            .get(&id)
            .ok_or_else(|| EngineError::Load(format!("no file for track {id}")))?;
        TrackBuffer::load(&decoder, path, sr)
    };
    let mut write = |l: &[f32], r: &[f32]| sink.write(l, r);
    render_windowed(&config.engine, &timeline, frames, &mut load, &mut write)?;
    let peak = sink.peak();
    sink.finish()?;
    let elapsed = started.elapsed().as_secs_f64();
    let seconds = frames as f64 / f64::from(sr);
    println!(
        "rendered {} to {} in {elapsed:.1} s ({:.0}x real time); sample peak {:.2} dBFS",
        clock(seconds),
        args.output.display(),
        seconds / elapsed.max(1e-9),
        20.0 * f64::from(peak).max(1e-12).log10(),
    );
    Ok(ExitCode::SUCCESS)
}

/// A timeline file and the files its clips need. A clip's `path` (relative to the timeline
/// file) must hash to its track id; clips without one are found through the library.
fn from_file(
    path: &Path,
    config: &Config,
    db: Option<&Path>,
) -> anyhow::Result<(Timeline, HashMap<TrackId, PathBuf>)> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let limits = TimelineLimits {
        decks: config.engine.decks,
        ..TimelineLimits::default()
    };
    let timeline = Timeline::from_json(&text, &limits)
        .with_context(|| format!("loading {}", path.display()))?;
    let base = path.parent().unwrap_or(Path::new("."));
    let mut paths: HashMap<TrackId, PathBuf> = HashMap::new();
    let mut missing = Vec::new();
    for clip in &timeline.clips {
        let id = clip.media.track_id;
        if paths.contains_key(&id) {
            continue;
        }
        match &clip.media.path {
            Some(p) => {
                let file = base.join(p);
                let actual = dj_library::hash_file(&file)
                    .with_context(|| format!("hashing {}", file.display()))?;
                if actual != id {
                    bail!(
                        "{} has content hash {actual}, but the timeline says {id}",
                        file.display()
                    );
                }
                paths.insert(id, file);
            }
            None => missing.push(id),
        }
    }
    if !missing.is_empty() {
        let db = db.map_or_else(crate::paths::default_db, Path::to_path_buf);
        let library = Library::open(&db).with_context(|| format!("opening {}", db.display()))?;
        let known: HashMap<TrackId, PathBuf> = library
            .tracks()?
            .into_iter()
            .map(|row| (row.track_id, row.path))
            .collect();
        for id in missing {
            let file = known.get(&id).with_context(|| {
                format!("track {id} has no path and is not in {}", db.display())
            })?;
            paths.insert(id, file.clone());
        }
    }
    Ok((timeline, paths))
}

/// Brings the library up to date for `dir`, plans a set through its tracks and compiles it.
fn auto(
    dir: &Path,
    args: &RenderArgs,
    config: &Config,
) -> anyhow::Result<(Compiled, HashMap<TrackId, PathBuf>)> {
    crate::analyze::run(AnalyzeArgs {
        dir: dir.to_owned(),
        common: args.common.clone(),
        workers: args.workers,
        report: None,
    })?;
    let db = args
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let library = Library::open(&db).with_context(|| format!("opening {}", db.display()))?;
    if library.job_counts()?.queued > 0 {
        bail!("analysis did not finish; run `dj analyze` and look at its errors");
    }
    let decoder = SymphoniaDecoder;
    let mut tracks = Vec::new();
    let mut paths = HashMap::new();
    for row in library.tracks()? {
        if !row.path.starts_with(dir) {
            continue;
        }
        let (analysis, duration_s) = match row.outcome {
            Some(AnalysisOutcome::Complete(a)) => {
                let d = a.duration_s;
                (Some(Arc::new(*a)), d)
            }
            Some(AnalysisOutcome::Failed(_)) => {
                // Playable with a plain crossfade; its length comes from decoding it.
                match TrackBuffer::load(&decoder, &row.path, config.engine.sample_rate_hz) {
                    Ok(t) => (
                        None,
                        t.frames() as f64 / f64::from(config.engine.sample_rate_hz),
                    ),
                    Err(e) => {
                        tracing::warn!("leaving out {}: {e}", row.path.display());
                        continue;
                    }
                }
            }
            None => continue,
        };
        paths.insert(row.track_id, row.path);
        tracks.push(PlanTrack {
            id: row.track_id,
            analysis,
            duration_s,
        });
    }
    if tracks.is_empty() {
        bail!("no playable tracks under {}", dir.display());
    }
    let planner = Planner::new(tracks, config);
    let plan = planner.plan_set(None, &[])?;
    let compiled = compile(&planner, &plan, config)?;
    Ok((compiled, paths))
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

fn name(paths: &HashMap<TrackId, PathBuf>, id: TrackId) -> String {
    paths
        .get(&id)
        .and_then(|p| p.file_name())
        .map_or_else(|| id.to_string(), |n| n.to_string_lossy().into_owned())
}

#[allow(clippy::print_stdout)]
fn print_set(c: &Compiled, paths: &HashMap<TrackId, PathBuf>) {
    println!("set: {} tracks", c.tracks.len());
    if let Some(first) = c.tracks.first() {
        println!("  {}  {}", clock(first.start_s), name(paths, first.track));
    }
    for t in &c.transitions {
        println!(
            "  {}  {:?} -> {}",
            clock(t.pivot_s),
            t.template,
            name(paths, t.to)
        );
    }
}

fn write_set_list(
    out: &Path,
    c: &Compiled,
    paths: &HashMap<TrackId, PathBuf>,
) -> anyhow::Result<()> {
    let path_of = |id: TrackId| {
        paths
            .get(&id)
            .map_or_else(|| id.to_string(), |p| p.display().to_string())
    };
    let tracks: Vec<_> = c
        .tracks
        .iter()
        .map(|t| {
            BTreeMap::from([
                ("track_id", serde_json::json!(t.track.to_string())),
                ("path", serde_json::json!(path_of(t.track))),
                ("deck", serde_json::json!(t.deck)),
                ("start_s", serde_json::json!(t.start_s)),
                ("end_s", serde_json::json!(t.end_s)),
            ])
        })
        .collect();
    let transitions: Vec<_> = c
        .transitions
        .iter()
        .map(|t| {
            BTreeMap::from([
                ("template", serde_json::json!(t.template)),
                ("from", serde_json::json!(path_of(t.from))),
                ("to", serde_json::json!(path_of(t.to))),
                ("start_s", serde_json::json!(t.start_s)),
                ("pivot_s", serde_json::json!(t.pivot_s)),
                ("end_s", serde_json::json!(t.end_s)),
            ])
        })
        .collect();
    let doc = serde_json::json!({ "tracks": tracks, "transitions": transitions });
    std::fs::write(out, serde_json::to_string_pretty(&doc)?)
        .with_context(|| format!("writing {}", out.display()))
}
