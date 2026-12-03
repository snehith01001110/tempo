//! The mix map against fixture truth (TR-08, AN-01): how songs end and open, what sounds
//! around each mix point, each beat's level per EQ band, and which bars repeat which.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use std::collections::BTreeMap;

use dj_core::analysis::{Ending, IntroKind, TrackAnalysis};
use dj_core::config::{BeatTrackerChoice, MixMapConfig};
use dj_dsp::{Biquad, Isolator, k_weighting};
use dj_fixtures::{DrumPattern, GroundTruth, IntroKind as TruthIntro, Rendered, Vocal};

/// A detected fade-out starts within this many bars of the truth.
const FADE_TOLERANCE_BARS: f64 = 1.0;
/// Band levels agree with the stems' within this, dB (AN-01).
const BAND_TOLERANCE_DB: f32 = 1.0;
/// Band levels are compared where the stems' band is at least this loud, LUFS (below it the
/// band holds only filter skirts and reverb tails).
const BAND_COMPARE_FROM_LUFS: f32 = -50.0;
/// Bars of one section label that share a repetition group, at least (AN-01).
const SAME_LABEL_SAME_GROUP: f64 = 0.9;
/// Where the truth has a bassline or a kick over the four bars after a point, the low band
/// there is at least this close to the body's, dB.
const LOW_PRESENT_DB: f32 = -12.0;
/// Where it has neither, the low band is at least this far below the body's, dB.
const LOW_ABSENT_DB: f32 = -20.0;
/// Disagreements known and recorded (`docs/acceptance/m10.md`, AN-01): a bassline alone, two
/// bars of notes on the beat and between, pulses like drums (0.31 against the drums' 0.30 and
/// up on two-bar spans). Without a percussive split the mix sees no difference; AN-03's split
/// decides. Listed so that anything new still fails.
const KNOWN: &[&str] = &["irregular_structure_124: bar 13: drums before true (truth false)"];

#[test]
fn the_mix_map_matches_the_truth() {
    let with_models = support::models_dir().is_some();
    let mut analyzer = support::analyzer(with_models, BeatTrackerChoice::BeatThisSmall);
    let mut wrong = Vec::new();
    let mut band_worst = (0.0f32, String::new());
    let mut band_compared = 0usize;
    let (mut label_bars, mut label_kept, mut group_kept) = (0, 0, 0);
    let mut points_checked = 0usize;
    for spec in dj_fixtures::catalog() {
        let r = dj_fixtures::render(&spec);
        let a = support::analyze(&mut analyzer, &r);
        let Some(map) = a.mix_map.as_ref() else {
            continue;
        };
        let bar_s = 240.0 / r.truth.bpm;
        let ending_ok = match (r.truth.fade_out_start_s, map.ending) {
            (Some(t), Ending::FadeOut { start_s }) => {
                (start_s - t).abs() <= FADE_TOLERANCE_BARS * bar_s
            }
            (Some(_), _) => false,
            (None, Ending::FadeOut { .. }) => false,
            (None, _) => true,
        };
        let intro_ok = matches!(
            (r.truth.intro_kind, map.intro),
            (TruthIntro::Beatless, IntroKind::Beatless)
                | (TruthIntro::DrumsOnly, IntroKind::DrumsOnly)
                | (TruthIntro::FullBand, IntroKind::FullBand)
                | (TruthIntro::VocalFirst, _)
        );
        println!(
            "{:26} ending {:?} (truth fade {:?}) intro {:?} (truth {:?}) points {} body {:.1}",
            spec.name,
            map.ending,
            r.truth.fade_out_start_s.map(|t| (t * 10.0).round() / 10.0),
            map.intro,
            r.truth.intro_kind,
            map.points.len(),
            map.body_lufs
        );
        if !ending_ok {
            wrong.push(format!("{}: ending", spec.name));
        }
        if !intro_ok {
            wrong.push(format!("{}: intro", spec.name));
        }

        // Band levels against the stems through the same crossovers.
        let (worst, n) = band_error(&a, &r);
        band_compared += n;
        if worst > band_worst.0 {
            band_worst = (worst, spec.name.clone());
        }
        if worst > BAND_TOLERANCE_DB {
            wrong.push(format!("{}: band levels off by {worst:.2} dB", spec.name));
        }

        // What needs the analysis's bars to be the truth's bars.
        let e = support::evaluate(&a, &r.truth, !with_models);
        if !e.downbeats_ok || e.alt_octave || e.abstained || r.truth.expect_low_meter_confidence {
            println!(
                "{:26} (bars differ from the truth: fields by bar not checked)",
                ""
            );
            continue;
        }
        let (bars, by_label, by_group) = repetition_agreement(&a, &r.truth);
        label_bars += bars;
        label_kept += by_label;
        group_kept += by_group;
        let (checked, faults) = surfaced_fields(&a, &r.truth);
        points_checked += checked;
        wrong.extend(faults.into_iter().map(|f| format!("{}: {f}", spec.name)));
    }
    let label_share = label_kept as f64 / label_bars.max(1) as f64;
    let group_share = group_kept as f64 / label_bars.max(1) as f64;
    println!(
        "bands: worst {:.3} dB ({}) over {band_compared} beat-bands; repetition: same label same \
         group {label_kept}/{label_bars} = {:.1} %, same group same label {group_kept}/{label_bars} \
         = {:.1} %; points checked {points_checked}",
        band_worst.0,
        band_worst.1,
        100.0 * label_share,
        100.0 * group_share
    );
    if label_share < SAME_LABEL_SAME_GROUP {
        wrong.push(format!(
            "repetition: same label same group {:.1} %",
            100.0 * label_share
        ));
    }
    assert!(band_compared > 0);
    assert!(points_checked > 0);
    for known in KNOWN {
        println!(
            "known: {known} (present: {})",
            wrong.iter().any(|w| w == known)
        );
    }
    wrong.retain(|w| !KNOWN.contains(&w.as_str()));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The largest difference between the analysis's band levels and the stems' over the beats
/// where the stems' band sounds, and how many beat-bands were compared. The reference splits
/// each stem by the engine's isolator, sums the bands, then weights them.
fn band_error(a: &TrackAnalysis, r: &Rendered) -> (f32, usize) {
    let (Some(grid), Some(map)) = (a.grid.as_ref(), a.mix_map.as_ref()) else {
        return (0.0, 0);
    };
    assert_eq!(map.beat_band_lufs.len(), grid.beats.len());
    let cfg = MixMapConfig::default();
    let sr = r.stems.sample_rate_hz;
    let frames = r.left.len();
    let mut power = [
        vec![0.0f64; frames],
        vec![0.0f64; frames],
        vec![0.0f64; frames],
    ];
    let (shelf, hp) = k_weighting(f64::from(sr));
    for ch in 0..2 {
        let mut summed = [
            vec![0.0f64; frames],
            vec![0.0f64; frames],
            vec![0.0f64; frames],
        ];
        for (_, channels) in &r.stems.stems {
            let mut iso = Isolator::new(cfg.band_low_mid_hz, cfg.band_mid_high_hz, f64::from(sr));
            for (i, &x) in channels[ch].iter().enumerate() {
                let (lo, mid, hi) = iso.split(x);
                summed[0][i] += f64::from(lo);
                summed[1][i] += f64::from(mid);
                summed[2][i] += f64::from(hi);
            }
        }
        for (band, signal) in summed.iter().enumerate() {
            let (mut s1, mut s2) = (Biquad::new(shelf), Biquad::new(hp));
            for (i, &x) in signal.iter().enumerate() {
                let y = s2.tick(s1.tick(x));
                power[band][i] += y * y;
            }
        }
    }
    let times: Vec<f64> = grid.beats.iter().map(|b| b.time_s).collect();
    let (mut worst, mut n) = (0.0f32, 0usize);
    for (i, &t) in times.iter().enumerate() {
        // The last beat lasts as long as the one before it.
        let end = times
            .get(i + 1)
            .copied()
            .unwrap_or_else(|| t + (t - times[i.saturating_sub(1)]));
        // Each span starts 10 ms early, as the analysis defines it.
        let (lo, hi) = (
            (((t - 0.010) * f64::from(sr)).round().max(0.0) as usize).min(frames),
            (((end - 0.010) * f64::from(sr)).round().max(0.0) as usize).min(frames),
        );
        if hi <= lo {
            continue;
        }
        for (band, p) in power.iter().enumerate() {
            let ms = p[lo..hi].iter().sum::<f64>() / (hi - lo) as f64;
            let reference = (-0.691 + 10.0 * ms.max(1e-30).log10()) as f32;
            if reference < BAND_COMPARE_FROM_LUFS {
                continue;
            }
            n += 1;
            worst = worst.max((map.beat_band_lufs[i][band] - reference).abs());
        }
    }
    (worst, n)
}

/// What a truth section is made of: two sections with the same label are the same material.
fn label(truth: &GroundTruth, section: usize) -> String {
    let s = &truth.spec.sections[section];
    format!(
        "{:?} {:?} bass {} chords {} lead {} vocal {:?}",
        s.drums, s.hats, s.bass, s.chords, s.lead, s.vocal
    )
}

/// Bars counted for repetition: how many; of each label's bars, how many sit in its
/// commonest group; of each group's bars, how many carry its commonest label.
fn repetition_agreement(a: &TrackAnalysis, truth: &GroundTruth) -> (usize, usize, usize) {
    let Some(rep) = a.repetition.as_ref() else {
        return (0, 0, 0);
    };
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (si, s) in truth.sections.iter().enumerate() {
        for bar in s.start_bar..s.start_bar + s.bars as i32 {
            if let Some(g) = rep.group_of(bar) {
                pairs.push((label(truth, si), g.to_string()));
            }
        }
    }
    let majority = |flip: bool| {
        let mut counts: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
        for (l, g) in &pairs {
            let (k, v) = if flip { (g, l) } else { (l, g) };
            *counts.entry(k).or_default().entry(v).or_default() += 1;
        }
        counts
            .values()
            .map(|c| c.values().copied().max().unwrap_or(0))
            .sum::<usize>()
    };
    println!(
        "{:26} groups by section {:?}",
        "",
        truth
            .sections
            .iter()
            .map(|s| rep.group_of(s.start_bar))
            .collect::<Vec<_>>()
    );
    (pairs.len(), majority(false), majority(true))
}

/// Each surfaced field against the truth, where the truth is unanimous over the field's span:
/// how many points were checked, and what was wrong.
fn surfaced_fields(a: &TrackAnalysis, truth: &GroundTruth) -> (usize, Vec<String>) {
    let map = a.mix_map.as_ref().unwrap();
    let mut faults = Vec::new();
    let section_of = |bar: i32| {
        truth
            .sections
            .iter()
            .position(|s| bar >= s.start_bar && bar < s.start_bar + s.bars as i32)
    };
    let spec_of = |bar: i32| section_of(bar).map(|i| &truth.spec.sections[i]);
    let keyed = truth.key.is_some();
    let drums = |bar: i32| spec_of(bar).map(|s| s.drums != DrumPattern::None);
    let pitched = |bar: i32| {
        spec_of(bar).map(|s| keyed && (s.bass || s.chords || s.lead || s.vocal != Vocal::None))
    };
    // Toms (the percussion pattern) fill the low band without a kick: not judged.
    let low = |bar: i32| {
        section_of(bar)
            .filter(|&i| truth.spec.sections[i].drums != DrumPattern::Percussion)
            .map(|i| truth.sections[i].has_kick || truth.sections[i].has_bassline)
    };
    // The value over bars `from..to` when every bar agrees (and the truth covers them all).
    let unanimous = |f: &dyn Fn(i32) -> Option<bool>, from: i32, to: i32| {
        let v: Vec<Option<bool>> = (from..to).map(f).collect();
        let first = v.first().copied().flatten()?;
        v.iter().all(|x| *x == Some(first)).then_some(first)
    };
    // Points inside a recorded fade-out are not judged: the music thins out.
    let end_bar = truth
        .fade_out_start_s
        .and_then(|t| truth.beats.iter().find(|b| b.time_s >= t).map(|b| b.bar))
        .unwrap_or(i32::MAX);
    let mut checked = 0;
    for p in &map.points {
        if p.bar + 4 > end_bar {
            continue;
        }
        checked += 1;
        if let Some(t) = unanimous(&drums, p.bar, p.bar + 4)
            && t != p.drums_after
        {
            faults.push(format!(
                "bar {}: drums after {} (truth {t})",
                p.bar, p.drums_after
            ));
        }
        if let Some(t) = unanimous(&drums, p.bar - 2, p.bar)
            && t != p.drums_before
        {
            faults.push(format!(
                "bar {}: drums before {} (truth {t})",
                p.bar, p.drums_before
            ));
        }
        if let Some(t) = unanimous(&pitched, p.bar, p.bar + 4)
            && t != p.pitched_after
        {
            faults.push(format!(
                "bar {}: pitched after {} (truth {t})",
                p.bar, p.pitched_after
            ));
        }
        match unanimous(&low, p.bar, p.bar + 4) {
            Some(true) if p.low_after_db < LOW_PRESENT_DB => faults.push(format!(
                "bar {}: low after {:.1} dB with a bassline or kick",
                p.bar, p.low_after_db
            )),
            Some(false) if p.low_after_db > LOW_ABSENT_DB => faults.push(format!(
                "bar {}: low after {:.1} dB with neither",
                p.bar, p.low_after_db
            )),
            _ => {}
        }
        if let Some(si) = section_of(p.bar) {
            let half = (p.bar - truth.sections[si].start_bar) % 8 != 0;
            if half != p.half_phrase {
                faults.push(format!("bar {}: half phrase {}", p.bar, p.half_phrase));
            }
        }
    }
    // Where the drums start: the first bar of the first section with drums.
    let truth_drums = truth
        .spec
        .sections
        .iter()
        .zip(&truth.sections)
        .find(|(s, _)| s.drums != DrumPattern::None)
        .map(|(_, t)| t.start_s);
    let bar_s = 240.0 / truth.bpm;
    match (truth_drums, map.drums_start_s) {
        (Some(t), Some(d)) if (t - d).abs() <= 0.5 * bar_s => {}
        (None, None) => {}
        (t, d) => faults.push(format!("drums start {d:?} (truth {t:?})")),
    }
    // A quiet outro: the last section has no drums and no bass.
    let last = truth.spec.sections.last();
    let quiet_truth = truth.fade_out_start_s.is_none()
        && truth.sections.len() > 1
        && last.is_some_and(|s| s.drums == DrumPattern::None && !s.bass);
    let quiet = matches!(map.ending, Ending::QuietOutro { .. });
    if quiet != quiet_truth {
        faults.push(format!(
            "ending {:?} (quiet outro truth {quiet_truth})",
            map.ending
        ));
    }
    (checked, faults)
}
