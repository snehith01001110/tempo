//! `dj analyze --report`: a per-track summary for checking analysis by eye and ear.
//!
//! For every analyzed track it writes a row to `report.md` and `report.json` (tempo, key and
//! meter next to the file's tag hints, flagging disagreements), and a click-overlay WAV: the
//! track at -6 dB with clicks on beats, accented clicks on downbeats and a low tone at section
//! boundaries. When both Beat This! models are present, each track is also analyzed with the
//! small model and the grids are compared.

use std::path::Path;

use anyhow::Context;
use dj_analysis::Analyzer;
use dj_analysis::decode::{FileDecoder, file_decoder};
use dj_core::analysis::{AnalysisOutcome, BeatGrid, TrackAnalysis};
use dj_core::config::{BeatTrackerChoice, Config};
use dj_core::decode::Decoder;
use dj_core::music::KeyRelation;
use dj_library::TrackRow;
use serde::Serialize;

#[derive(Serialize)]
struct Row {
    file: String,
    tracker: String,
    bpm: f64,
    alt_bpm: Option<f64>,
    tag_bpm: Option<String>,
    bpm_vs_tag: String,
    key: Option<String>,
    key_confidence: f32,
    tag_key: Option<String>,
    key_vs_tag: String,
    meter_confidence: f32,
    grid_stability: f32,
    integrated_lufs: f64,
    sections: String,
    small_model: Option<ModelComparison>,
    clicks_wav: Option<String>,
    failure: Option<String>,
}

#[derive(Serialize)]
struct ModelComparison {
    bpm: f64,
    /// Share of full-model beats with a small-model beat within 10 ms.
    beats_agree: f32,
    /// Whether both put the downbeats on the same beats.
    downbeats_agree: bool,
}

pub(crate) fn write(
    rows: &[TrackRow],
    dir: &Path,
    config: &Config,
    models: &Path,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let decoder = file_decoder().clone();
    let both_models = Analyzer::new(
        dj_core::config::AnalysisConfig {
            beat_tracker: BeatTrackerChoice::BeatThisFull,
            ..config.analysis.clone()
        },
        Some(models),
    )
    .resolved_tracker()
        == dj_analysis::ResolvedTracker::BeatThisFull
        && Analyzer::new(
            dj_core::config::AnalysisConfig {
                beat_tracker: BeatTrackerChoice::BeatThisSmall,
                ..config.analysis.clone()
            },
            Some(models),
        )
        .resolved_tracker()
            == dj_analysis::ResolvedTracker::BeatThisSmall;
    let mut small = both_models.then(|| {
        Analyzer::new(
            dj_core::config::AnalysisConfig {
                beat_tracker: BeatTrackerChoice::BeatThisSmall,
                ..config.analysis.clone()
            },
            Some(models),
        )
    });

    let mut out = Vec::new();
    for row in rows {
        let file = row.path.display().to_string();
        let analysis = match &row.outcome {
            Some(AnalysisOutcome::Complete(a)) => a,
            Some(AnalysisOutcome::Failed(f)) => {
                out.push(failure_row(file, f.reason.clone()));
                continue;
            }
            None => continue,
        };
        let comparison = match small.as_mut() {
            Some(s)
                if analysis
                    .provenance
                    .beat_tracker
                    .starts_with("beat_this_full") =>
            {
                s.analyze_file(&decoder, &row.path, row.track_id)
                    .ok()
                    .and_then(|(other, _)| compare(analysis, &other))
            }
            _ => None,
        };
        let stem = row
            .path
            .file_stem()
            .map_or_else(|| "track".to_owned(), |s| s.to_string_lossy().into_owned());
        let clicks = dir.join(format!("{stem}.clicks.wav"));
        let clicks_wav = match write_click_overlay(&decoder, &row.path, analysis, &clicks) {
            Ok(()) => Some(clicks.display().to_string()),
            Err(e) => {
                tracing::warn!("click overlay for {file}: {e:#}");
                None
            }
        };
        out.push(summarize(file, analysis, comparison, clicks_wav));
    }
    std::fs::write(dir.join("report.json"), serde_json::to_string_pretty(&out)?)?;
    std::fs::write(dir.join("report.md"), markdown(&out))?;
    Ok(())
}

fn failure_row(file: String, reason: String) -> Row {
    Row {
        file,
        tracker: String::new(),
        bpm: 0.0,
        alt_bpm: None,
        tag_bpm: None,
        bpm_vs_tag: String::new(),
        key: None,
        key_confidence: 0.0,
        tag_key: None,
        key_vs_tag: String::new(),
        meter_confidence: 0.0,
        grid_stability: 0.0,
        integrated_lufs: 0.0,
        sections: String::new(),
        small_model: None,
        clicks_wav: None,
        failure: Some(reason),
    }
}

fn summarize(
    file: String,
    a: &TrackAnalysis,
    small_model: Option<ModelComparison>,
    clicks_wav: Option<String>,
) -> Row {
    let grid = a.grid.as_ref();
    let bpm = grid.map_or(0.0, |g| g.tempo.bpm);
    let alt = grid.and_then(|g| g.tempo.alt_bpm);
    let tag_bpm = a.tags.bpm.as_ref();
    let bpm_vs_tag = match tag_bpm.and_then(|t| t.parsed) {
        None => "no tag".to_owned(),
        Some(t) => {
            let close = |x: f64| (x - t).abs() / t <= 0.01;
            if close(bpm) {
                "agrees".to_owned()
            } else if alt.is_some_and(close) || close(bpm * 2.0) || close(bpm / 2.0) {
                "half/double".to_owned()
            } else {
                "DISAGREES".to_owned()
            }
        }
    };
    let tag_key = a.tags.key.as_ref();
    let key_vs_tag = match (a.key.key, tag_key.and_then(|t| t.parsed)) {
        (_, None) => "no tag".to_owned(),
        (None, Some(_)) => "no key detected".to_owned(),
        (Some(k), Some(t)) => match k.relation(t) {
            KeyRelation::Same => "agrees".to_owned(),
            KeyRelation::Relative => "relative".to_owned(),
            KeyRelation::Adjacent => "adjacent".to_owned(),
            KeyRelation::Clash => "DISAGREES".to_owned(),
        },
    };
    let sections = a
        .sections
        .iter()
        .map(|s| format!("{}:{}{:?}", s.start_bar, s.bars, s.role).to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    Row {
        file,
        tracker: a.provenance.beat_tracker.clone(),
        bpm,
        alt_bpm: alt,
        tag_bpm: tag_bpm.map(|t| format!("{} ({:?})", t.raw, t.source)),
        bpm_vs_tag,
        key: a.key.key.map(|k| format!("{k} ({})", k.circle_position())),
        key_confidence: a.key.confidence,
        tag_key: tag_key.map(|t| format!("{} ({:?})", t.raw, t.source)),
        key_vs_tag,
        meter_confidence: grid.map_or(0.0, |g| g.meter_confidence),
        grid_stability: grid.map_or(0.0, |g| g.grid_stability),
        integrated_lufs: a.loudness.integrated_lufs,
        sections,
        small_model,
        clicks_wav,
        failure: None,
    }
}

fn compare(full: &TrackAnalysis, small: &TrackAnalysis) -> Option<ModelComparison> {
    let (a, b) = (full.grid.as_ref()?, small.grid.as_ref()?);
    let near = |g: &BeatGrid, t: f64| {
        let i = g.beats.partition_point(|x| x.time_s < t);
        [i.checked_sub(1), Some(i)]
            .into_iter()
            .flatten()
            .filter_map(|j| g.beats.get(j))
            .min_by(|x, y| (x.time_s - t).abs().total_cmp(&(y.time_s - t).abs()))
            .copied()
    };
    let mut agree = 0usize;
    let mut downbeats_agree = true;
    for beat in &a.beats {
        if let Some(other) = near(b, beat.time_s)
            && (other.time_s - beat.time_s).abs() <= 0.010
        {
            agree += 1;
            if (other.beat_in_bar == 1) != (beat.beat_in_bar == 1) {
                downbeats_agree = false;
            }
        }
    }
    Some(ModelComparison {
        bpm: b.tempo.bpm,
        beats_agree: agree as f32 / a.beats.len().max(1) as f32,
        downbeats_agree,
    })
}

/// Writes the track at -6 dB with a click per beat (accented on downbeats) and a low tone at
/// each section start, as 16-bit stereo at the file's rate.
fn write_click_overlay(
    decoder: &FileDecoder,
    path: &Path,
    analysis: &TrackAnalysis,
    out: &Path,
) -> anyhow::Result<()> {
    let audio = decoder.decode(path)?;
    let sr = audio.sample_rate_hz;
    let frames = audio.frames();
    let left = &audio.channels[0];
    let right = audio.channels.get(1).unwrap_or(left);
    let mut overlay = vec![0.0f32; frames];
    let mut add_burst = |time_s: f64, hz: f64, len_s: f64, gain: f32| {
        let start = (time_s * f64::from(sr)).round();
        if start < 0.0 {
            return;
        }
        let start = start as usize;
        let len = (len_s * f64::from(sr)) as usize;
        for i in 0..len {
            let Some(slot) = overlay.get_mut(start + i) else {
                break;
            };
            let t = i as f64 / f64::from(sr);
            let env = (-t / (len_s / 4.0)).exp();
            *slot += gain * (env * (std::f64::consts::TAU * hz * t).sin()) as f32;
        }
    };
    if let Some(grid) = &analysis.grid {
        for beat in &grid.beats {
            if beat.beat_in_bar == 1 {
                add_burst(beat.time_s, 2_000.0, 0.03, 0.6);
            } else {
                add_burst(beat.time_s, 1_000.0, 0.02, 0.35);
            }
        }
    }
    for section in &analysis.sections {
        add_burst(section.start_s, 330.0, 0.25, 0.5);
    }
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: sr,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(out, spec)?;
    for i in 0..frames {
        for ch in [left[i], right[i]] {
            let v = (0.5 * ch + overlay[i]).clamp(-1.0, 1.0);
            writer.write_sample((v * 32_767.0) as i16)?;
        }
    }
    writer.finalize()?;
    Ok(())
}

fn markdown(rows: &[Row]) -> String {
    let mut s = String::from(
        "# Analysis report\n\nListen to each `.clicks.wav`: clicks should sit on the kick, accented \
         clicks on the one, and the low tone where a new section starts.\n\n\
         | File | Tracker | BPM | Tag BPM | | Key | Conf | Tag key | | Meter | Grid | LUFS | Small model | Sections |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in rows {
        if let Some(f) = &r.failure {
            s.push_str(&format!("| {} | FAILED: {f} |||||||||||||\n", r.file));
            continue;
        }
        let small = r.small_model.as_ref().map_or("-".to_owned(), |c| {
            format!(
                "{:.2} BPM, {:.0}% beats agree, downbeats {}",
                c.bpm,
                100.0 * c.beats_agree,
                if c.downbeats_agree { "agree" } else { "DIFFER" }
            )
        });
        s.push_str(&format!(
            "| {} | {} | {:.2}{} | {} | {} | {} | {:.2} | {} | {} | {:.2} | {:.2} | {:.1} | {} | {} |\n",
            r.file,
            r.tracker,
            r.bpm,
            r.alt_bpm.map_or(String::new(), |a| format!(" (alt {a:.1})")),
            r.tag_bpm.as_deref().unwrap_or("-"),
            r.bpm_vs_tag,
            r.key.as_deref().unwrap_or("none"),
            r.key_confidence,
            r.tag_key.as_deref().unwrap_or("-"),
            r.key_vs_tag,
            r.meter_confidence,
            r.grid_stability,
            r.integrated_lufs,
            small,
            r.sections
        ));
    }
    s
}
