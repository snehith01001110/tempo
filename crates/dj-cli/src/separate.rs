//! `dj separate`: split files into stems with the research-only `htdemucs` (personal build
//! only, ADR 0024). Stems go into a stem store (ST-03); `--raw` also writes each stem as planar
//! little-endian `f32` for comparison with the reference implementation.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::Context;
use clap::Args;
use dj_analysis::decode::SymphoniaDecoder;
use dj_analysis::htdemucs::{HtDemucs, SAMPLE_RATE_HZ};
use dj_analysis::models::ModelStore;
use dj_analysis::{AnalysisError, StemSeparator, hash_file};
use dj_core::decode::Decoder;
use dj_core::stems::{Stem, StemStore};
use dj_library::FsStemStore;
use dj_library::stems::STORED_STEMS;

use crate::analyze::Common;

/// `dj separate`.
#[derive(Debug, Args)]
pub(crate) struct SeparateArgs {
    /// Audio files.
    #[arg(required = true)]
    pub(crate) files: Vec<PathBuf>,
    /// The stem store to write into (`<out>/v2/...`).
    #[arg(long)]
    pub(crate) out: PathBuf,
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
    let models = crate::paths::models_dir(args.common.models.clone());
    let store = ModelStore::with_research_models(&models, true);
    let threads = args.threads.unwrap_or(stems_cfg.threads as usize);
    let mut separator = HtDemucs::load(&store, threads)?;
    let id = separator.id();
    let stem_store = FsStemStore::new(&args.out);
    for file in &args.files {
        let track = hash_file(file)?;
        let started = Instant::now();
        let audio = SymphoniaDecoder
            .decode(file)
            .with_context(|| format!("decoding {}", file.display()))?;
        let decoded_s = started.elapsed().as_secs_f64();
        let seconds = audio.frames() as f64 / f64::from(audio.sample_rate_hz);
        // At the model's rate the stems go straight into the store as they are made, so
        // memory does not grow with the track; otherwise they are collected and resampled.
        let streamed = audio.sample_rate_hz == SAMPLE_RATE_HZ && !args.raw;
        let stems = if streamed {
            let n = audio.channels.len();
            let mut writer = stem_store.writer(track, &id, audio.sample_rate_hz, n)?;
            let mut silence = Vec::new();
            separator.separate_into(
                &audio,
                &STORED_STEMS,
                &mut |pieces| {
                    for (stem, [l, r]) in pieces {
                        silence.resize(l.len(), 0.0);
                        let channels: Vec<&[f32]> = (0..n)
                            .map(|c| match c {
                                0 => *l,
                                1 => *r,
                                _ => silence.as_slice(),
                            })
                            .collect();
                        writer
                            .push(*stem, &channels)
                            .map_err(|e| AnalysisError::Failed(e.to_string()))?;
                    }
                    Ok(())
                },
                &mut |_, _| {},
            )?;
            writer.finish()?;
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
            let dir = args.out.join("raw");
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
    println!("separator {id}; stems in {}", args.out.display());
    Ok(ExitCode::SUCCESS)
}
