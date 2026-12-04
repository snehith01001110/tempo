//! `dj separate`: split files into stems with the research-only `htdemucs` (personal build
//! only, ADR 0024). Stems go into a stem store (ST-03); `--raw` also writes each stem as planar
//! little-endian `f32` for comparison with the reference implementation.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::Context;
use clap::Args;
use dj_analysis::decode::file_decoder;
use dj_analysis::htdemucs::{HtDemucs, SAMPLE_RATE_HZ};
use dj_analysis::models::ModelStore;
use dj_analysis::{StemSeparator, hash_file};
use dj_core::decode::Decoder;
use dj_core::stems::{Stem, StemStore};
use dj_library::FsStemStore;
use dj_library::stems::STORED_STEMS;

use crate::analyze::Common;

/// `dj separate`.
#[derive(Debug, Args)]
pub(crate) struct SeparateArgs {
    /// Audio files.
    #[arg(required_unless_present = "library")]
    pub(crate) files: Vec<PathBuf>,
    /// The stem store to write into (`<out>/v2/...`).
    #[arg(long, required_unless_present = "library")]
    pub(crate) out: Option<PathBuf>,
    /// Instead of files: separate every track of this folder whose stems are not ready into
    /// the library's own stem store (beside `--db`) and measure them, as the live process's
    /// background job does, so `dj audit` of the folder plans with stems (TX-06).
    #[arg(long, conflicts_with_all = ["files", "out", "raw"])]
    pub(crate) library: Option<PathBuf>,
    /// With `--library`: take the tracks in reverse path order (a second process on the same
    /// folder then meets the first in the middle).
    #[arg(long, requires = "library")]
    pub(crate) reverse: bool,
    #[command(flatten)]
    pub(crate) common: Common,
    /// Inference threads (default: from config).
    #[arg(long)]
    pub(crate) threads: Option<usize>,
    /// Also write all four stems as raw planar f32 (`<out>/raw/<name>.<stem>.f32`).
    #[arg(long)]
    pub(crate) raw: bool,
}

#[allow(clippy::print_stdout)] // progress for the operator
pub(crate) fn run(args: SeparateArgs) -> anyhow::Result<ExitCode> {
    let config = crate::analyze::load_config(args.common.config.as_deref())?;
    let stems_cfg = &config.analysis.stems;
    anyhow::ensure!(
        stems_cfg.allow_research_models,
        "htdemucs is research-only: set analysis.stems.allow_research_models = true (ADR 0024)"
    );
    if let Some(dir) = &args.library {
        return library(&args, dir, &config);
    }
    let Some(out) = args.out.clone() else {
        anyhow::bail!("--out is needed with files");
    };
    let models = crate::paths::models_dir(args.common.models.clone());
    let store = ModelStore::with_research_models(&models, true);
    let threads = args.threads.unwrap_or(stems_cfg.threads as usize);
    let mut separator = HtDemucs::load(&store, threads)?;
    let id = separator.id();
    let stem_store = FsStemStore::new(&out);
    for file in &args.files {
        let track = hash_file(file)?;
        let started = Instant::now();
        let audio = file_decoder()
            .decode(file)
            .with_context(|| format!("decoding {}", file.display()))?;
        let decoded_s = started.elapsed().as_secs_f64();
        let seconds = audio.frames() as f64 / f64::from(audio.sample_rate_hz);
        // At the model's rate the stems go straight into the store as they are made, so
        // memory does not grow with the track; otherwise they are collected and resampled.
        let streamed = audio.sample_rate_hz == SAMPLE_RATE_HZ && !args.raw;
        let stems = if streamed {
            crate::stems::htdemucs_into_store(
                &mut separator,
                track,
                &audio,
                &stem_store,
                &mut || true,
            )?;
            None
        } else {
            let wanted: &[Stem] = if args.raw { &Stem::ALL } else { &STORED_STEMS };
            let stems = separator.separate_stems(&audio, wanted, &mut |_, _| {})?;
            stem_store.save(track, &id, &stems)?;
            Some(stems)
        };
        let separated_s = started.elapsed().as_secs_f64() - decoded_s;
        drop(audio);
        if let Some(stems) = stems.filter(|_| args.raw) {
            let dir = out.join("raw");
            std::fs::create_dir_all(&dir)?;
            let name = file
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            for (stem, channels) in &stems.stems {
                let mut bytes = Vec::new();
                for ch in channels {
                    for v in ch {
                        bytes.extend_from_slice(&v.to_le_bytes());
                    }
                }
                std::fs::write(dir.join(format!("{name}.{}.f32", stem.name())), bytes)?;
            }
        }
        println!(
            "{}: {seconds:.1} s of audio, decoded in {decoded_s:.1} s, separated in \
             {separated_s:.1} s ({:.1}x real time) on {threads} threads, total {:.1} s",
            file.display(),
            seconds / separated_s.max(1e-9),
            started.elapsed().as_secs_f64()
        );
    }
    println!("separator {id}; stems in {}", out.display());
    Ok(ExitCode::SUCCESS)
}

/// `dj separate --library`: every track of the folder, into the library's stem store.
#[allow(clippy::print_stdout)] // progress for the operator
fn library(
    args: &SeparateArgs,
    dir: &std::path::Path,
    config: &dj_core::config::Config,
) -> anyhow::Result<ExitCode> {
    anyhow::ensure!(
        config.analysis.stems.separator == "htdemucs",
        "--library separates with analysis.stems.separator = \"htdemucs\""
    );
    let tracks = crate::library::tracks(dir, &args.common, None, config, false, None)?;
    let db = args
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let models = crate::paths::models_dir(args.common.models.clone());
    let mut todo: Vec<crate::stems::StemTrack> = tracks
        .plan
        .iter()
        .filter_map(|t| {
            Some(crate::stems::StemTrack {
                id: t.id,
                path: tracks.paths.get(&t.id)?.clone(),
                beats: t
                    .analysis
                    .as_ref()
                    .and_then(|a| a.grid.as_ref())
                    .map(|g| g.beats.iter().map(|b| b.time_s).collect())
                    .unwrap_or_default(),
            })
        })
        .collect();
    todo.sort_by(|a, b| a.path.cmp(&b.path));
    if args.reverse {
        todo.reverse();
    }
    let total = todo.len();
    let started = Instant::now();
    let mut done = 0usize;
    let (made, failed) =
        crate::stems::Separation::run_now(config, &models, &db, &todo, &mut |_, err| {
            done += 1;
            // Track names stay out of the output: it may be pasted into a record.
            match err {
                None => println!(
                    "{done} separated ({:.0} s so far, of {total} tracks)",
                    started.elapsed().as_secs_f64()
                ),
                Some(e) => println!("{done} failed: {e:#}"),
            }
        })?;
    println!(
        "{made} separated, {failed} failed, {} already ready; {:.0} s",
        total - made - failed,
        started.elapsed().as_secs_f64()
    );
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
