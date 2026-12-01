//! `dj render`: play a timeline through the engine into a WAV file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, bail};
use clap::Args;
use dj_analysis::decode::SymphoniaDecoder;
use dj_core::ids::TrackId;
use dj_core::timeline::{Timeline, TimelineLimits};
use dj_engine::{MediaLibrary, TrackBuffer, render, timeline_length, write_wav};
use dj_library::Library;

use crate::analyze::load_config;
use crate::paths;

/// `dj render`.
#[derive(Debug, Args)]
pub(crate) struct RenderArgs {
    /// Timeline JSON (format: schemas/timeline.schema.json).
    #[arg(long)]
    pub(crate) timeline: PathBuf,
    /// Output file: 32-bit float stereo WAV at the engine sample rate.
    pub(crate) output: PathBuf,
    /// Library database, used to find clips that have no `path` (default:
    /// $DJ_HOME/library.sqlite).
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// Configuration file (TOML). Defaults apply to anything it leaves out.
    #[arg(long)]
    pub(crate) config: Option<PathBuf>,
    /// Seconds rendered after the last clip ends, so effect tails finish.
    #[arg(long, default_value_t = 2.0)]
    pub(crate) tail: f64,
}

#[allow(clippy::print_stdout)] // the summary is the command's output
pub(crate) fn run(args: RenderArgs) -> anyhow::Result<ExitCode> {
    let config = load_config(args.config.as_deref())?;
    let text = std::fs::read_to_string(&args.timeline)
        .with_context(|| format!("reading {}", args.timeline.display()))?;
    let limits = TimelineLimits {
        decks: config.engine.decks,
        ..TimelineLimits::default()
    };
    let timeline = Timeline::from_json(&text, &limits)
        .with_context(|| format!("loading {}", args.timeline.display()))?;
    let base = args.timeline.parent().unwrap_or(Path::new("."));
    let media = load_media(
        &timeline,
        base,
        args.db.as_deref(),
        config.engine.sample_rate_hz,
    )?;
    if !(0.0..=600.0).contains(&args.tail) {
        bail!("--tail must be within 0..=600 seconds");
    }
    let frames = timeline_length(&timeline, args.tail);
    let started = Instant::now();
    let audio = render(&config.engine, &media, timeline, Vec::new(), frames)?;
    let elapsed = started.elapsed().as_secs_f64();
    write_wav(&args.output, &audio)?;
    let seconds = frames as f64 / f64::from(audio.sample_rate_hz);
    let peak = audio
        .left
        .iter()
        .chain(&audio.right)
        .fold(0.0f32, |m, v| m.max(v.abs()));
    println!(
        "rendered {seconds:.1} s to {} in {elapsed:.1} s ({:.0}x real time); sample peak {:.2} dBFS",
        args.output.display(),
        seconds / elapsed.max(1e-9),
        20.0 * f64::from(peak).max(1e-12).log10(),
    );
    Ok(ExitCode::SUCCESS)
}

/// Decodes every track the timeline uses. A clip's `path` (relative to the timeline file) is
/// used when present and must hash to the clip's track id; otherwise the library is asked.
fn load_media(
    timeline: &Timeline,
    base: &Path,
    db: Option<&Path>,
    sample_rate_hz: u32,
) -> anyhow::Result<MediaLibrary> {
    let mut paths: HashMap<TrackId, PathBuf> = HashMap::new();
    let mut missing = Vec::new();
    for clip in &timeline.clips {
        let id = clip.media.track_id;
        if paths.contains_key(&id) {
            continue;
        }
        match &clip.media.path {
            Some(p) => {
                let path = base.join(p);
                let actual = dj_library::hash_file(&path)
                    .with_context(|| format!("hashing {}", path.display()))?;
                if actual != id {
                    bail!(
                        "{} has content hash {actual}, but the timeline says {id}",
                        path.display()
                    );
                }
                paths.insert(id, path);
            }
            None => missing.push(id),
        }
    }
    if !missing.is_empty() {
        let db = db.map_or_else(paths::default_db, Path::to_path_buf);
        let library = Library::open(&db).with_context(|| format!("opening {}", db.display()))?;
        let known: HashMap<TrackId, PathBuf> = library
            .tracks()?
            .into_iter()
            .map(|row| (row.track_id, row.path))
            .collect();
        for id in missing {
            let path = known.get(&id).with_context(|| {
                format!("track {id} has no path and is not in {}", db.display())
            })?;
            paths.insert(id, path.clone());
        }
    }
    let decoder = SymphoniaDecoder;
    let mut media = MediaLibrary::new();
    for (id, path) in paths {
        let track = TrackBuffer::load(&decoder, &path, sample_rate_hz)?;
        media.insert(id, track);
    }
    Ok(media)
}
