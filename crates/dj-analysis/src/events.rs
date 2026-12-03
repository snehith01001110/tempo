//! Musical events, section labels and the hook (AN-02, AN-04, ADR 0032).
//!
//! Events come from signal features of the beat analysis, no model: whether drums play over
//! each bar (the mix map's test), the low band below 150 Hz (kicks count), the low band's
//! floor (what sounds between the kicks: the bass), and attack density and brightness.
//!
//! - A **breakdown** is a run of at least `breakdown_min_bars` bars inside the body (between
//!   the first and the last bar with drums) without drums or without the low band.
//! - A **drop** is a beat, near the end of a breakdown or a build, where the bass comes back to
//!   its body level with drums. It is placed on the beat where the bass returns, so a bar
//!   numbering that is a beat or two off (a kick-only intro hides the downbeat) does not move
//!   it.
//! - A **build** ends where a drop lands, after or inside a breakdown: drums back without the
//!   bass, or the breakdown's last bars getting steadily denser or brighter.
//!
//! Sections are then labelled from the events, the repetition groups (AN-01), the hook
//! (AN-04) and where they sit in the song. Labels and the hook are a function of what the
//! analysis stores, so they are made again when vocal activity becomes known (AN-03).

use dj_core::analysis::{
    BarSpan, EventKind, Hook, MusicalEvent, Section, SectionKind, SectionLabel, TrackAnalysis,
};
use dj_core::config::EventsConfig;

use crate::onset::{ONSET_FPS, OnsetEnvelope};
use crate::structure;

/// What one bar sounds like, for event detection.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BarEvidence {
    /// Bar number.
    pub(crate) bar: i32,
    /// Start, seconds.
    pub(crate) start: f64,
    /// End, seconds.
    pub(crate) end: f64,
    /// Drums play over it.
    pub(crate) drums: bool,
    /// The low band's level relative to the body's, dB (kicks count): its median beat.
    pub(crate) low_db: f32,
    /// The low band's floor (its quietest fifth of 10 ms frames) relative to the body's, dB.
    pub(crate) bass_db: f32,
    /// Mean attack strength.
    pub(crate) density: f32,
    /// Spectral centroid, in mel bands.
    pub(crate) brightness: f32,
}

fn db(p: f64) -> f32 {
    if p <= 1e-20 {
        -200.0
    } else {
        (10.0 * p.log10()) as f32
    }
}

/// The evidence for every bar of `bars`, and each beat's low-band floor relative to the body's
/// (dB), to place a drop on its beat.
pub(crate) fn evidence(
    bars: &[structure::BarSpan],
    bar_drums: &[(i32, bool)],
    beat_times: &[f64],
    beat_bass_db: &[f32],
    onset: &OnsetEnvelope,
) -> (Vec<BarEvidence>, Vec<f32>) {
    let floor_between = |t0: f64, t1: f64| {
        let n = onset.low_power.len();
        let a = ((t0 * ONSET_FPS).round().max(0.0) as usize).min(n);
        let e = ((t1 * ONSET_FPS).round().max(0.0) as usize).min(n).max(a);
        let mut low: Vec<f32> = onset.low_power[a..e].to_vec();
        low.sort_by(f32::total_cmp);
        low.get((low.len().saturating_sub(1)) / 5)
            .map_or(-200.0, |p| db(f64::from(*p)))
    };
    let frames = |b: &structure::BarSpan| {
        let n = onset.low_power.len().min(onset.strength.len());
        let a = ((b.start * ONSET_FPS).round().max(0.0) as usize).min(n);
        let e = ((b.end * ONSET_FPS).round().max(0.0) as usize).min(n);
        (a, e.max(a))
    };
    let mut floors: Vec<f32> = Vec::with_capacity(bars.len());
    let mut out: Vec<BarEvidence> = bars
        .iter()
        .map(|b| {
            let (a, e) = frames(b);
            let floor = floor_between(b.start, b.end);
            floors.push(floor);
            let n = (e - a).max(1) as f32;
            let density = onset.strength[a..e].iter().sum::<f32>() / n;
            let (mut num, mut den) = (0.0f64, 0.0f64);
            for frame in onset.mel.get(a..e).unwrap_or_default() {
                for (k, v) in frame.iter().enumerate() {
                    num += k as f64 * f64::from(*v);
                    den += f64::from(*v);
                }
            }
            let (i0, i1) = (
                beat_times.partition_point(|t| *t < b.start - 1e-3),
                beat_times.partition_point(|t| *t < b.end - 1e-3),
            );
            // The median beat: one kick ringing into a bar that is otherwise silent (a grid
            // that stretches a bar over a beatless passage) leaves the bar quiet.
            let mut low: Vec<f32> = beat_bass_db.get(i0..i1).unwrap_or_default().to_vec();
            low.sort_by(f32::total_cmp);
            let low_db = low.get(low.len() / 2).copied().unwrap_or(-40.0);
            BarEvidence {
                bar: b.bar,
                start: b.start,
                end: b.end,
                drums: bar_drums.iter().any(|(bar, d)| *bar == b.bar && *d),
                low_db,
                bass_db: floor,
                density,
                brightness: if den > 0.0 { (num / den) as f32 } else { 0.0 },
            }
        })
        .collect();
    // The body's bass floor: where the bass is fullest (the 90th percentile of bars), so a
    // song whose bass plays a third of the time still has a body to measure against.
    let mut sorted = floors.clone();
    sorted.sort_by(f32::total_cmp);
    let body = sorted
        .get(((sorted.len().saturating_sub(1)) as f64 * 0.9).round() as usize)
        .copied()
        .unwrap_or(-200.0);
    for (e, f) in out.iter_mut().zip(&floors) {
        e.bass_db = (f - body).max(-60.0);
    }
    let beat_floors = beat_times
        .iter()
        .enumerate()
        .map(|(i, &t)| {
            let next = beat_times.get(i + 1).copied().unwrap_or(t + 0.5);
            (floor_between(t, next) - body).max(-60.0)
        })
        .collect();
    (out, beat_floors)
}

/// Power mean of levels in dB.
fn mean_db(values: &[f32]) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    let p = values
        .iter()
        .map(|v| 10f64.powf(f64::from(*v) / 10.0))
        .sum::<f64>()
        / values.len() as f64;
    Some(db(p))
}

/// Breakdowns, builds and drops, in time order. `beats` are the grid's beat times and
/// `beat_floor_db` each beat's low-band floor relative to the body's (to place a drop on the
/// beat where the bass returns).
pub(crate) fn detect(
    bars: &[BarEvidence],
    beats: &[(f64, i32)],
    beat_floor_db: &[f32],
    cfg: &EventsConfig,
) -> Vec<MusicalEvent> {
    let quiet = |b: &BarEvidence| !b.drums || b.low_db <= -cfg.low_absent_db;
    // The body: from the first to the last bar with drums over a sounding low band (an intro
    // of percussion without a kick is not a breakdown).
    let Some(first) = bars.iter().position(|b| !quiet(b)) else {
        return Vec::new();
    };
    let last = bars.iter().rposition(|b| !quiet(b)).unwrap_or(first);
    let bass_absent = |b: &BarEvidence| b.bass_db <= -cfg.bass_absent_db;
    let span = |lo: usize, hi: usize| (bars[lo].start, bars[hi - 1].end);

    // Breakdowns: runs of quiet bars inside the body.
    let mut breakdowns: Vec<(usize, usize)> = Vec::new();
    let mut i = first;
    while i <= last {
        if !quiet(&bars[i]) {
            i += 1;
            continue;
        }
        let lo = i;
        while i <= last && quiet(&bars[i]) {
            i += 1;
        }
        if i - lo >= cfg.breakdown_min_bars as usize {
            breakdowns.push((lo, i));
        }
    }

    let mean = |lo: usize, hi: usize, f: &dyn Fn(&BarEvidence) -> f32| {
        let n = hi.saturating_sub(lo).max(1) as f32;
        bars[lo..hi].iter().map(f).sum::<f32>() / n
    };
    let mut events = Vec::new();
    for &(lo, hi) in &breakdowns {
        // A build of drums without the bass may follow the breakdown.
        let mut b = hi;
        while b < bars.len() && bars[b].drums && !quiet(&bars[b]) && bass_absent(&bars[b]) {
            b += 1;
        }
        let drums_build = (b - hi >= cfg.build_min_bars as usize).then_some((hi, b));
        let land = drums_build.map_or(hi, |(_, e)| e);
        // The drop: the bass back at its body level, with drums, having risen; placed on the
        // beat where it returns (from a bar before the landing bar to its end, so a bar
        // numbering a beat or two off does not hide it).
        let drop = (land >= 2 && land < bars.len())
            .then(|| {
                let before = mean(land - 2, land, &|e| e.bass_db);
                let drums_after = bars[land..(land + 2).min(bars.len())]
                    .iter()
                    .any(|b| b.drums);
                drop_beat(&bars[land - 1], &bars[land], beats, beat_floor_db, cfg)
                    .map(|(t, after)| (t, after - before))
                    .filter(|(_, rise)| drums_after && *rise >= cfg.drop_min_rise_db)
            })
            .flatten();
        // A rising build in the breakdown's last bars, when a drop follows.
        let rising = match (drop, drums_build) {
            (Some(_), None) => rising_tail(&bars[lo..hi], cfg).map(|k| (hi - k, hi)),
            _ => None,
        };
        let breakdown_end = rising.map_or(hi, |(s, _)| s);
        if breakdown_end - lo >= cfg.breakdown_min_bars as usize {
            let (s, e) = span(lo, breakdown_end);
            events.push(MusicalEvent {
                kind: EventKind::Breakdown,
                start_bar: bars[lo].bar,
                bars: (breakdown_end - lo) as u32,
                start_s: s,
                end_s: e,
                strength: -mean(lo, breakdown_end, &|e| e.low_db),
            });
        }
        if let (Some((bs, be)), Some(_)) = (drums_build.or(rising), drop) {
            let (s, e) = span(bs, be);
            let rise = if drums_build.is_some() {
                0.0
            } else {
                let d0 = bars[bs].density.max(1e-6);
                (bars[be - 1].density - d0) / d0
            };
            events.push(MusicalEvent {
                kind: EventKind::Build,
                start_bar: bars[bs].bar,
                bars: (be - bs) as u32,
                start_s: s,
                end_s: e,
                strength: rise,
            });
        }
        if let Some((t, rise)) = drop {
            let bar = beats
                .iter()
                .find(|(bt, _)| (*bt - t).abs() < 1e-9)
                .map_or(bars[land].bar, |(_, b)| *b);
            events.push(MusicalEvent {
                kind: EventKind::Drop,
                start_bar: bar,
                bars: 0,
                start_s: t,
                end_s: t,
                strength: rise,
            });
        }
    }
    events.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
    events
}

/// The beat where the bass returns, from the start of `prev` to the end of `landing`: the
/// first beat whose floor, and the mean floor over the two bars from it, are within
/// `drop_bass_within_db` of the body. Returns its time and that mean.
fn drop_beat(
    prev: &BarEvidence,
    landing: &BarEvidence,
    beats: &[(f64, i32)],
    floor: &[f32],
    cfg: &EventsConfig,
) -> Option<(f64, f32)> {
    let bar_len = (landing.end - landing.start).max(0.1);
    let (lo, hi) = (prev.start - 1e-3, landing.end - 1e-3);
    let n = beats.len().min(floor.len());
    (0..n)
        .filter(|&j| beats[j].0 >= lo && beats[j].0 < hi)
        .find_map(|j| {
            let t = beats[j].0;
            let k = beats[j..n].partition_point(|(bt, _)| *bt < t + 2.0 * bar_len - 1e-3);
            let after = mean_db_floor(&floor[j..j + k]);
            (floor[j] >= -cfg.drop_bass_within_db && after >= -cfg.drop_bass_within_db)
                .then_some((t, after))
        })
}

/// Arithmetic mean of floors in dB (they are already relative levels).
fn mean_db_floor(v: &[f32]) -> f32 {
    if v.is_empty() {
        return -60.0;
    }
    v.iter().sum::<f32>() / v.len() as f32
}

/// The longest tail of `bars` (at least `rising_build_min_bars`, at most 8) over which attack density
/// or brightness rises along a line, with the low band absent or falling.
fn rising_tail(bars: &[BarEvidence], cfg: &EventsConfig) -> Option<usize> {
    let min = cfg.rising_build_min_bars.max(2) as usize;
    (min..=bars.len().min(8)).rev().find(|&k| {
        let tail = &bars[bars.len() - k..];
        let low_ok = tail.last().map(|b| b.low_db) <= tail.first().map(|b| b.low_db)
            || tail.iter().all(|b| b.low_db <= -10.0);
        let rises = |f: &dyn Fn(&BarEvidence) -> f32| {
            let ys: Vec<f32> = tail.iter().map(f).collect();
            let (slope, fit) = fit_line(&ys);
            let y0 = ys.first().copied().unwrap_or(0.0).abs().max(1e-6);
            slope > 0.0
                && fit >= f64::from(cfg.build_min_fit)
                && (slope * (k - 1) as f64) as f32 / y0 >= cfg.build_min_rise
        };
        low_ok && (rises(&|b| b.density) || rises(&|b| b.brightness))
    })
}

/// Least-squares slope of `ys` over their index, and the share of variance it explains.
fn fit_line(ys: &[f32]) -> (f64, f64) {
    let n = ys.len() as f64;
    if n < 2.0 {
        return (0.0, 0.0);
    }
    let mx = (n - 1.0) / 2.0;
    let my = ys.iter().map(|y| f64::from(*y)).sum::<f64>() / n;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (i, y) in ys.iter().enumerate() {
        let (dx, dy) = (i as f64 - mx, f64::from(*y) - my);
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    if sxx <= 0.0 || syy <= 0.0 {
        return (0.0, 0.0);
    }
    (sxy / sxx, sxy * sxy / (sxx * syy))
}

/// Chooses the hook and labels every section, from what the analysis stores: its sections
/// (with their vocal activity, when a source has filled it), repetition groups, events and
/// per-beat loudness. Leaves both empty for a track without repetition.
pub fn describe(analysis: &mut TrackAnalysis, cfg: &EventsConfig) {
    let n = analysis.sections.len();
    for s in &mut analysis.sections {
        s.label = None;
    }
    analysis.hook = None;
    let Some(rep) = analysis.repetition.clone() else {
        return;
    };
    if n == 0 {
        return;
    }
    let group = |s: &Section| rep.group_of(s.start_bar);
    let groups: Vec<Option<u32>> = analysis.sections.iter().map(group).collect();
    let mut labels: Vec<Option<SectionLabel>> = vec![None; n];
    let set = |labels: &mut Vec<Option<SectionLabel>>, i: usize, kind, confidence| {
        if labels[i].is_none() {
            labels[i] = Some(SectionLabel { kind, confidence });
        }
    };

    // Events first.
    for (i, s) in analysis.sections.iter().enumerate() {
        let overlap = |e: &MusicalEvent| (e.end_s.min(s.end_s) - e.start_s.max(s.start_s)).max(0.0);
        let len = (s.end_s - s.start_s).max(1e-6);
        let bar_s = len / f64::from(s.bars.max(1));
        for kind in [EventKind::Breakdown, EventKind::Build] {
            if analysis
                .events
                .iter()
                .any(|e| e.kind == kind && overlap(e) >= 0.5 * len)
            {
                let k = if kind == EventKind::Breakdown {
                    SectionKind::Breakdown
                } else {
                    SectionKind::Build
                };
                set(&mut labels, i, k, 0.9);
            }
        }
        if analysis
            .events
            .iter()
            .any(|e| e.kind == EventKind::Drop && (e.start_s - s.start_s).abs() <= bar_s)
        {
            set(&mut labels, i, SectionKind::Drop, 0.9);
        }
    }
    // The opening and closing material (the first and last sections, with any sections of the
    // same material next to them): an intro or outro unless the body between repeats it.
    if n >= 2 {
        let mut head = groups.iter().take_while(|g| **g == groups[0]).count();
        let mut tail = groups
            .iter()
            .rev()
            .take_while(|g| **g == groups[n - 1])
            .count();
        // Opening and closing runs that meet leave no body: then only the first and the last
        // section can be intro and outro.
        if head + tail >= n {
            head = 1;
            tail = 1;
        }
        let body = |g: Option<u32>| head < n - tail && groups[head..n - tail].contains(&g);
        if head < n && !body(groups[0]) {
            for i in 0..head {
                set(&mut labels, i, SectionKind::Intro, 0.8);
            }
        }
        if tail < n && !body(groups[n - 1]) {
            for i in n - tail..n {
                set(&mut labels, i, SectionKind::Outro, 0.8);
            }
        }
    }

    // The hook: among material that is none of the above and occurs at least twice.
    let excluded: Vec<Option<u32>> = (0..n)
        .filter(|&i| labels[i].is_some())
        .map(|i| groups[i])
        .collect();
    let bar_levels = bar_levels(analysis);
    let vocals_known = analysis.sections.iter().all(|s| s.vocal_activity.is_some());
    let mut best: Option<(u32, f32)> = None;
    let mut candidates: Vec<u32> = groups.iter().flatten().copied().collect();
    candidates.sort_unstable();
    candidates.dedup();
    for g in candidates {
        if excluded.contains(&Some(g)) {
            continue;
        }
        let members: Vec<&Section> = analysis
            .sections
            .iter()
            .filter(|s| group(s) == Some(g))
            .collect();
        if members.len() < 2 {
            continue;
        }
        let sung = if vocals_known {
            members
                .iter()
                .map(|s| s.vocal_activity.unwrap_or(0.0))
                .sum::<f32>()
                / members.len() as f32
        } else {
            cfg.hook_unknown_vocal
        };
        let level = mean_db(
            &bar_levels
                .iter()
                .filter(|(bar, _)| rep.group_of(*bar) == Some(g))
                .map(|(_, l)| *l)
                .collect::<Vec<_>>(),
        )
        .unwrap_or(-200.0);
        let percentile = bar_levels.iter().filter(|(_, l)| *l <= level).count() as f32
            / bar_levels.len().max(1) as f32;
        let score = members.len() as f32 * sung * percentile;
        if score > 0.0 && best.is_none_or(|(_, b)| score > b) {
            best = Some((g, score));
        }
    }
    if let Some((g, score)) = best {
        let occurrences: Vec<BarSpan> = analysis
            .sections
            .iter()
            .filter(|s| group(s) == Some(g))
            .map(|s| BarSpan {
                start_bar: s.start_bar,
                bars: s.bars,
                start_s: s.start_s,
                end_s: s.end_s,
            })
            .collect();
        let strongest = strongest(&occurrences, &bar_levels, analysis, cfg);
        for (i, _) in groups.iter().enumerate().filter(|(_, x)| **x == Some(g)) {
            set(&mut labels, i, SectionKind::Hook, 0.7);
        }
        analysis.hook = Some(Hook {
            group: g,
            occurrences,
            strongest,
            score,
            vocals_known,
        });
    }
    // A bridge: material heard once, after the hook has come round twice.
    let hook_group = analysis.hook.as_ref().map(|h| h.group);
    let mut hooks_so_far = 0;
    for i in 0..n {
        if hook_group.is_some() && groups[i] == hook_group {
            hooks_so_far += 1;
        }
        let once = groups.iter().filter(|g| **g == groups[i]).count() == 1;
        if hooks_so_far >= 2 && once && i + 1 < n {
            set(&mut labels, i, SectionKind::Bridge, 0.5);
        }
        set(&mut labels, i, SectionKind::Verse, 0.5);
    }
    for (s, l) in analysis.sections.iter_mut().zip(labels) {
        s.label = l;
    }
}

/// Each bar's level (power mean of its beats' loudness), LUFS.
fn bar_levels(analysis: &TrackAnalysis) -> Vec<(i32, f32)> {
    let (Some(grid), Some(map)) = (&analysis.grid, &analysis.mix_map) else {
        return Vec::new();
    };
    let mut out: Vec<(i32, Vec<f32>)> = Vec::new();
    for (b, l) in grid.beats.iter().zip(&map.beat_lufs) {
        if b.bar < 1 {
            continue;
        }
        match out.last_mut() {
            Some((bar, v)) if *bar == b.bar => v.push(*l),
            _ => out.push((b.bar, vec![*l])),
        }
    }
    let last_section_end = analysis.sections.last().map_or(0, |s| {
        s.start_bar + i32::try_from(s.bars).unwrap_or(i32::MAX - s.start_bar)
    });
    out.into_iter()
        .filter(|(bar, _)| *bar < last_section_end)
        .filter_map(|(bar, v)| mean_db(&v).map(|l| (bar, l)))
        .collect()
}

/// The strongest `hook_strongest_bars` (or the whole occurrence, if shorter) inside the hook,
/// phrase-aligned (in steps of four bars) from an occurrence's start: the loudest by power
/// mean; the earliest wins a tie.
fn strongest(
    occurrences: &[BarSpan],
    bar_levels: &[(i32, f32)],
    analysis: &TrackAnalysis,
    cfg: &EventsConfig,
) -> BarSpan {
    let bar_start = |bar: i32| {
        analysis
            .grid
            .as_ref()
            .and_then(|g| g.bar_start_s(bar))
            .unwrap_or(0.0)
    };
    let mut best: Option<(BarSpan, f32)> = None;
    for o in occurrences {
        let len = cfg.hook_strongest_bars.min(o.bars).max(1);
        let mut offset = 0;
        while offset + len <= o.bars {
            let start = o.start_bar + offset as i32;
            let end = start + len as i32;
            let levels: Vec<f32> = bar_levels
                .iter()
                .filter(|(b, _)| *b >= start && *b < end)
                .map(|(_, l)| *l)
                .collect();
            let level = mean_db(&levels).unwrap_or(-200.0);
            let span = BarSpan {
                start_bar: start,
                bars: len,
                start_s: bar_start(start),
                end_s: if end >= o.start_bar + o.bars as i32 {
                    o.end_s
                } else {
                    bar_start(end)
                },
            };
            if best.is_none_or(|(_, l)| level > l + 1e-3) {
                best = Some((span, level));
            }
            offset += 4;
        }
    }
    best.map_or(
        occurrences.first().copied().unwrap_or(BarSpan {
            start_bar: 0,
            bars: 0,
            start_s: 0.0,
            end_s: 0.0,
        }),
        |(s, _)| s,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(i: i32, drums: bool, low: f32, bass: f32) -> BarEvidence {
        BarEvidence {
            bar: i,
            start: f64::from(i - 1) * 2.0,
            end: f64::from(i) * 2.0,
            drums,
            low_db: low,
            bass_db: bass,
            density: 1.0,
            brightness: 10.0,
        }
    }

    #[test]
    fn a_breakdown_then_drums_without_bass_then_the_bass_is_a_drop_after_a_build() {
        let cfg = EventsConfig::default();
        let mut bars = Vec::new();
        for i in 1..=8 {
            bars.push(bar(i, true, 0.0, 0.0));
        }
        for i in 9..=16 {
            bars.push(bar(i, false, -40.0, -40.0));
        }
        for i in 17..=20 {
            bars.push(bar(i, true, -1.0, -30.0));
        }
        for i in 21..=28 {
            bars.push(bar(i, true, 0.0, 0.0));
        }
        let beats: Vec<(f64, i32)> = (0..28 * 4)
            .map(|k| (f64::from(k) * 0.5, k / 4 + 1))
            .collect();
        let floor: Vec<f32> = beats
            .iter()
            .map(|(_, b)| bars[(*b - 1) as usize].bass_db)
            .collect();
        let ev = detect(&bars, &beats, &floor, &cfg);
        let kinds: Vec<(EventKind, i32, u32)> =
            ev.iter().map(|e| (e.kind, e.start_bar, e.bars)).collect();
        assert_eq!(
            kinds,
            vec![
                (EventKind::Breakdown, 9, 8),
                (EventKind::Build, 17, 4),
                (EventKind::Drop, 21, 0)
            ]
        );
        assert_eq!(ev[2].start_s, 40.0);
    }

    #[test]
    fn drums_without_bass_at_the_start_are_no_build_and_bass_entering_is_no_drop() {
        let cfg = EventsConfig::default();
        let mut bars = Vec::new();
        for i in 1..=16 {
            bars.push(bar(i, true, -1.0, -30.0));
        }
        for i in 17..=32 {
            bars.push(bar(i, true, 0.0, 0.0));
        }
        assert!(detect(&bars, &[], &[], &cfg).is_empty());
    }
}
