//! Writes synthetic fixtures (WAV + ground-truth JSON) to a directory.

use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use dj_fixtures::{Stop, WavFormat, catalog, mp3_sources, render, write_fixture, write_stems};

/// Generate synthetic audio fixtures with exact ground truth.
#[derive(Debug, Parser)]
#[command(name = "gen-fixtures")]
struct Args {
    /// Output directory (created if missing).
    out_dir: PathBuf,
    /// Only these fixtures (by name). Default: the whole catalog.
    #[arg(long = "only")]
    only: Vec<String>,
    /// Write 16-bit PCM with dither instead of 32-bit float.
    #[arg(long)]
    pcm16: bool,
    /// Also write the MP3 source fixtures (used by scripts/make-mp3-fixtures).
    #[arg(long)]
    mp3_sources: bool,
    /// List fixture names and purposes, then exit.
    #[arg(long)]
    list: bool,
    /// Also write each fixture's exact stems into `<out-dir>/stems/<name>/<stem>.wav`.
    #[arg(long)]
    stems: bool,
    /// Make each fixture about this many seconds long: its middle sections repeat, the intro
    /// and outro stay (named `<name>_<seconds>s`).
    #[arg(long)]
    length: Option<f64>,
    /// Cut a stop of digital silence into each fixture: `<at seconds>:<length seconds>`
    /// (repeatable; the fixture's name gains `_stop`).
    #[arg(long = "stop", value_parser = parse_stop)]
    stops: Vec<Stop>,
}

fn parse_stop(s: &str) -> Result<Stop, String> {
    let (a, l) = s.split_once(':').ok_or("expected <at>:<length>")?;
    Ok(Stop {
        at_s: a.parse().map_err(|e| format!("{e}"))?,
        length_s: l.parse().map_err(|e| format!("{e}"))?,
    })
}

#[allow(clippy::print_stdout)] // a generator reports what it wrote
fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let mut specs = catalog();
    if args.mp3_sources {
        specs.extend(mp3_sources());
    }
    if args.list {
        for s in &specs {
            println!("{:28} {}", s.name, s.purpose);
        }
        return Ok(());
    }
    if !args.only.is_empty() {
        for name in &args.only {
            anyhow::ensure!(
                specs.iter().any(|s| &s.name == name),
                "unknown fixture {name}"
            );
        }
        specs.retain(|s| args.only.contains(&s.name));
    }
    if let Some(seconds) = args.length {
        anyhow::ensure!(seconds > 0.0, "--length must be positive");
        specs = specs.iter().map(|s| s.at_length(seconds)).collect();
    }
    if !args.stops.is_empty() {
        for s in &mut specs {
            s.stops.extend(args.stops.iter().copied());
            s.name.push_str("_stop");
        }
    }
    std::fs::create_dir_all(&args.out_dir)
        .with_context(|| format!("creating {}", args.out_dir.display()))?;
    let format = if args.pcm16 {
        WavFormat::Pcm16
    } else {
        WavFormat::Float32
    };
    for spec in &specs {
        let rendered = render(spec);
        let path = write_fixture(&args.out_dir, &rendered, format)?;
        if args.stems {
            write_stems(&args.out_dir.join("stems").join(&spec.name), &rendered)?;
        }
        println!(
            "{}  {:6.1} s  {}",
            path.display(),
            rendered.truth.duration_s,
            spec.purpose
        );
    }
    Ok(())
}
