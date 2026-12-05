//! Tease and recall; loop-in (TX-08). Their intent is on [`TemplateKind::TeaseRecall`] and
//! [`TemplateKind::LoopIn`]; here, when a pair allows them and at what cost.

use dj_core::analysis::IntroKind;
use dj_core::transition::{LoopInParams, SwapPoint, TeaseParams};

use super::*;

/// Where a tease sits, in master beats from the real transition's pivot, and what it plays
/// (TX-08): compile and the prediction read the same numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TeaseSpan {
    /// First master beat of the tease (negative: before the pivot).
    pub(crate) from: f64,
    /// Master beat where it has gone (at most `-gap_bars` bars before the pivot).
    pub(crate) to: f64,
    /// B's beat index of the first teased beat (the hook's strongest bars).
    pub(crate) b_from: usize,
    /// Beats of A per bar.
    pub(crate) bar: f64,
}

impl TeaseSpan {
    /// The tease of `spec`, when it has one and both grids cover it.
    pub(crate) fn of(a: &Prepared, b: &Prepared, spec: &TransitionSpec) -> Option<Self> {
        let t = spec.params.tease?;
        let bar = f64::from(a.grid()?.beats_per_bar.max(1));
        let to = -f64::from(t.gap_bars) * bar;
        let from = to - f64::from(t.bars) * bar;
        let b_from = b.downbeat_index(t.hook_bar)?;
        Some(Self {
            from,
            to,
            b_from,
            bar,
        })
    }

    /// B's beat index teased at master beat `m` (inside the tease).
    pub(crate) fn b_beat(&self, m: f64) -> f64 {
        self.b_from as f64 + (m - self.from)
    }

    /// The tease's fader at master beat `m`: up over `fade` beats from its first downbeat,
    /// down over the `fade` beats before it ends, 0 outside.
    pub(crate) fn gain(&self, m: f64, level: f64, fade: f64) -> f64 {
        if m < self.from || m >= self.to {
            return 0.0;
        }
        let fade = fade.max(1e-3);
        let x = ((m - self.from) / fade)
            .min((self.to - m) / fade)
            .clamp(0.0, 1.0);
        level * (std::f64::consts::FRAC_PI_2 * x).sin()
    }
}

/// Where a loop-in's parts are, in master beats from its pivot (the loop's first downbeat).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LoopSpan {
    /// Beats looped: passes × a bar.
    pub(crate) looped: f64,
    /// Beats from the release over which A leaves.
    pub(crate) release: f64,
    /// Beats of B per bar (the bar that loops).
    pub(crate) bar: f64,
}

impl LoopSpan {
    /// The loop of `spec`, when it is a loop-in.
    pub(crate) fn of(a: &Prepared, spec: &TransitionSpec) -> Option<Self> {
        let l = spec.params.loop_in?;
        let bar = f64::from(a.grid()?.beats_per_bar.max(1));
        Some(Self {
            looped: f64::from(l.passes) * bar,
            release: f64::from(l.release_beats),
            bar,
        })
    }

    /// B's beat, counted from its entry bar's downbeat, playing at master beat `m` (from 0):
    /// the bar again and again, then on into the song from its second bar.
    pub(crate) fn b_offset(&self, m: f64) -> f64 {
        if m < self.looped {
            m.rem_euclid(self.bar)
        } else {
            self.bar + (m - self.looped)
        }
    }
}

/// Whether `t` has a vocal line over `[from, to)` of its time; `None` when its lines are
/// unknown.
fn sings_over(t: &Prepared, from: f64, to: f64) -> Option<bool> {
    t.vocal_lines()
        .map(|lines| lines.iter().any(|&(s, e)| s < to && e > from))
}

/// The mix map's facts at B's `bar`, for the misfit term.
fn facts_at(b: &Prepared, bar: i32) -> Option<Facts> {
    let map = b.mix_map()?;
    map.points
        .iter()
        .find(|m| m.bar == bar)
        .map(|m| Facts::of(m, false))
}

/// Offers tease-and-recall options from A to B (TX-08): a blend with a bass swap onto B's
/// hook (or a phrase before it), with 4 or 8 of the hook's strongest bars teased under A
/// 16 or 32 bars before it.
pub(super) fn tease_recall(
    p: &PairInput<'_>,
    cfg: &PlannerConfig,
    exits: &[Point],
    ratio: f64,
    gap: f64,
    out: &mut Best,
) {
    let te = &cfg.tease;
    if !te.enabled || !p.teases || p.express || p.window.is_some() {
        return;
    }
    if (ratio - 1.0).abs() > 1e-6
        || crate::tempo::class(gap, &cfg.tempo) != crate::tempo::SyncClass::Free
    {
        return;
    }
    let (a, b) = (p.a, p.b);
    let Some(hook) = b.analysis().and_then(|x| x.hook.as_ref()) else {
        return;
    };
    let (Some(h0), Some(bar_a), Some(bar_b)) = (
        b.downbeat_index(hook.strongest.start_bar),
        a.grid().map(|g| f64::from(g.beats_per_bar.max(1))),
        b.grid().map(|g| f64::from(g.beats_per_bar.max(1))),
    ) else {
        return;
    };
    if (bar_a - bar_b).abs() > 1e-9 {
        return;
    }
    let bar = bar_a;
    let phrase = cfg.transitions.phrase_bars as i32;
    let (b_start, b_end) = b.audible();
    // The real entry: on the hook, or a phrase before it so the blend leads into it.
    let mut entries: Vec<Point> = Vec::new();
    for o in hook.occurrences.iter().take(te.occurrences as usize) {
        if b_end - o.start_s < te.remaining_s {
            continue;
        }
        for (k, entry_bar) in [o.start_bar, o.start_bar - phrase].into_iter().enumerate() {
            let Some(t) = b.bar_time(entry_bar) else {
                continue;
            };
            if t < b_start - EPS_S || (k > 0 && !b.is_phrase_start(entry_bar)) {
                continue;
            }
            entries.push(Point {
                facts: facts_at(b, entry_bar),
                ..Point::plain(Some(entry_bar), t, 1.0)
            });
        }
    }
    if entries.is_empty() {
        return;
    }
    let max_pitch = i8::try_from(cfg.key.max_pitch_shift_semitones).unwrap_or(0);
    let length = te.blend_beats;
    let template = TemplateKind::TeaseRecall;
    for exit in exits {
        let Some(exit_bar) = exit.bar.filter(|&x| !exit.half && a.is_phrase_start(x)) else {
            continue;
        };
        let Some(a0) = a.downbeat_index(exit_bar) else {
            continue;
        };
        for entry in &entries {
            let Some(entry_bar) = entry.bar else {
                continue;
            };
            let Some(b0) = b.downbeat_index(entry_bar) else {
                continue;
            };
            let Some(clock) =
                SyncClock::new(a, a0, b, b0, 1.0, length, cfg.tempo.ramp_max_change_per_bar)
            else {
                continue;
            };
            if clock.max_deviation > stretch_limit(p, cfg, exit.time, entry.time) {
                continue;
            }
            let (Some(a_end), Some(b_free)) = (
                a.beat_time(a0 as f64 + f64::from(length)),
                clock.b_native_from(b),
            ) else {
                continue;
            };
            if a_end > a.audible().1 + EPS_S || b_free > b_end {
                continue;
            }
            for &bars in &te.bars {
                if bars > hook.strongest.bars {
                    continue;
                }
                for &gap_bars in &te.gap_bars {
                    let to = -f64::from(gap_bars) * bar;
                    let from = to - f64::from(bars) * bar;
                    // The tease plays before any tempo ramp, at A's own tempo.
                    if to > -f64::from(clock.before) || (a0 as f64) + from < 0.0 {
                        continue;
                    }
                    let (Some(ta0), Some(ta1), Some(tb0), Some(tb1)) = (
                        a.beat_time(a0 as f64 + from),
                        a.beat_time(a0 as f64 + to),
                        b.beat_time(h0 as f64),
                        b.beat_time(h0 as f64 + f64::from(bars) * bar),
                    ) else {
                        continue;
                    };
                    if ta0 < p.a_free_from_s - EPS_S || ta0 < a.audible().0 - EPS_S {
                        continue;
                    }
                    if h0 as f64 + f64::from(bars) * bar > (b.beat_count() as f64) - 1.0 {
                        continue;
                    }
                    // B stretched to A's tempo over the tease.
                    let stretch = ((tb1 - tb0) / (ta1 - ta0).max(1e-6) - 1.0).abs();
                    if stretch > cfg.tempo.stretch_max_with_vocal {
                        continue;
                    }
                    // Never two voices: B's vocal stays in only where A is silent (or the
                    // teased bars are), and leaves with its stems where A may sing.
                    let vocal = match (
                        sings_over(a, ta0, ta1),
                        b.has_stems(),
                        sings_over(b, tb0, tb1),
                    ) {
                        (Some(false), _, _) => true,
                        (_, true, _) => false,
                        (_, false, Some(false)) => true,
                        _ => continue,
                    };
                    let params = TechniqueParams {
                        bass_swap: Some(SwapPoint::Middle),
                        tease: Some(TeaseParams {
                            hook_bar: hook.strongest.start_bar,
                            bars,
                            gap_bars,
                            vocal,
                        }),
                        ..TechniqueParams::default()
                    };
                    let t_base = cfg.templates.get(template).base;
                    let moment = cue_cost(cfg, template, exit, entry)
                        + misfit(cfg, p, template, exit, entry, Some(a_end));
                    let overlap = body_cost(cfg, p, exit, entry);
                    let level = level_cost(cfg, p, ta0, b_free);
                    let base = t_base + moment + overlap + level;
                    let period = a.beat_period().unwrap_or(0.5);
                    for pitch in pitch_options(p, max_pitch) {
                        let cost = base + harmony(cfg, p, template, pitch);
                        let parts = parts(
                            t_base,
                            moment,
                            overlap,
                            level,
                            harmony_parts(cfg, p, template, pitch),
                        );
                        offer(
                            out,
                            cfg,
                            p,
                            Choice {
                                risky: false,
                                spec: TransitionSpec {
                                    template,
                                    express: false,
                                    outgoing: a.id(),
                                    incoming: b.id(),
                                    outgoing_bar: Some(exit_bar),
                                    outgoing_s: exit.time,
                                    incoming_bar: Some(entry_bar),
                                    incoming_s: entry.time,
                                    length_beats: length,
                                    length_s: f64::from(length) * period,
                                    tempo: TempoPlan::Synced {
                                        beats_ratio: 1.0,
                                        ramp_before_beats: clock.before,
                                        ramp_after_beats: clock.after,
                                    },
                                    pitch_shift_semitones: pitch,
                                    params,
                                    link: None,
                                },
                                cost,
                                parts,
                                b_free_from_s: b_free,
                                tempo_gap: None,
                            },
                        );
                    }
                }
            }
        }
    }
}

/// Offers loop-in options from A to B (TX-08): B opens at full band (or with a voice), so
/// one bar of its beat, from a phrase start with drums, loops under A from A's phrase start,
/// then releases into the song as A leaves.
pub(super) fn loop_in(
    p: &PairInput<'_>,
    cfg: &PlannerConfig,
    exits: &[Point],
    ratio: f64,
    gap: f64,
    out: &mut Best,
) {
    let li = &cfg.loop_in;
    if !li.enabled || p.express || p.window.is_some() {
        return;
    }
    if (ratio - 1.0).abs() > 1e-6
        || crate::tempo::class(gap, &cfg.tempo) != crate::tempo::SyncClass::Free
    {
        return;
    }
    let (a, b) = (p.a, p.b);
    let Some(map) = b.mix_map() else {
        return;
    };
    if !matches!(map.intro, IntroKind::FullBand | IntroKind::VocalFirst) {
        return;
    }
    let (Some(bar_a), Some(bar_b)) = (
        a.grid().map(|g| f64::from(g.beats_per_bar.max(1))),
        b.grid().map(|g| f64::from(g.beats_per_bar.max(1))),
    ) else {
        return;
    };
    if (bar_a - bar_b).abs() > 1e-9 {
        return;
    }
    let bar = bar_a;
    let (b_start, b_end) = b.audible();
    let entries: Vec<(Point, usize, f64)> = map
        .points
        .iter()
        .filter(|m| m.time_s >= b_start - EPS_S && b.is_phrase_start(m.bar) && m.drums_after)
        .take(li.entries as usize)
        .filter_map(|m| {
            let b0 = b.downbeat_index(m.bar)?;
            // One bar of B: its own period, for the stretch.
            let len = b.beat_time(b0 as f64 + bar)? - b.beat_time(b0 as f64)?;
            // A voice in the looped bar repeats unless its stem is muted.
            let sung = sings_over(b, m.time_s, m.time_s + len);
            let unsung =
                sung == Some(false) || (sung.is_none() && map.intro != IntroKind::VocalFirst);
            if !(b.has_stems() || unsung) {
                return None;
            }
            let point = Point {
                facts: Some(Facts::of(m, false)),
                ..Point::plain(Some(m.bar), m.time_s, 0.8)
            };
            Some((point, b0, len / bar))
        })
        .collect();
    if entries.is_empty() {
        return;
    }
    let max_pitch = i8::try_from(cfg.key.max_pitch_shift_semitones).unwrap_or(0);
    let template = TemplateKind::LoopIn;
    let release = li.release_beats;
    for exit in exits {
        let Some(exit_bar) = exit.bar.filter(|&x| !exit.half && a.is_phrase_start(x)) else {
            continue;
        };
        let Some(a0) = a.downbeat_index(exit_bar) else {
            continue;
        };
        for (entry, b0, b_period) in &entries {
            let Some(entry_bar) = entry.bar else {
                continue;
            };
            for &passes in &li.passes {
                let looped = f64::from(passes) * bar;
                let a_rel = a0 + passes as usize * bar as usize;
                // The release is a blend from A's beat after the loop into B's second bar.
                let Some(clock) = SyncClock::new(
                    a,
                    a_rel,
                    b,
                    b0 + bar as usize,
                    1.0,
                    release,
                    cfg.tempo.ramp_max_change_per_bar,
                ) else {
                    continue;
                };
                let limit = stretch_limit(p, cfg, exit.time, entry.time);
                if clock.max_deviation > limit {
                    continue;
                }
                let (Some(ta0), Some(ta_rel), Some(a_ramp), Some(a_end), Some(b_free)) = (
                    a.beat_time(a0 as f64),
                    a.beat_time(a_rel as f64),
                    clock.a_ramp_start(a),
                    a.beat_time(a_rel as f64 + f64::from(release)),
                    clock.b_native_from(b),
                ) else {
                    continue;
                };
                // The looped bar plays at A's tempo.
                let a_period = (ta_rel - ta0) / looped.max(1.0);
                if (b_period / a_period.max(1e-6) - 1.0).abs() > limit {
                    continue;
                }
                let a_start = ta0.min(a_ramp);
                if a_start < p.a_free_from_s - EPS_S
                    || a_end > a.audible().1 + EPS_S
                    || b_free > b_end
                {
                    continue;
                }
                let params = TechniqueParams {
                    loop_in: Some(LoopInParams {
                        passes,
                        release_beats: release,
                    }),
                    ..TechniqueParams::default()
                };
                let length = passes * bar as u32 + release;
                let t_base = cfg.templates.get(template).base;
                let moment = cue_cost(cfg, template, exit, entry)
                    + misfit(cfg, p, template, exit, entry, Some(a_end));
                let overlap = body_cost(cfg, p, exit, entry);
                let level = level_cost(cfg, p, a_start, b_free);
                let base = t_base + moment + overlap + level;
                let period = a.beat_period().unwrap_or(0.5);
                for pitch in pitch_options(p, max_pitch) {
                    let cost = base + harmony(cfg, p, template, pitch);
                    let parts = parts(
                        t_base,
                        moment,
                        overlap,
                        level,
                        harmony_parts(cfg, p, template, pitch),
                    );
                    offer(
                        out,
                        cfg,
                        p,
                        Choice {
                            risky: false,
                            spec: TransitionSpec {
                                template,
                                express: false,
                                outgoing: a.id(),
                                incoming: b.id(),
                                outgoing_bar: Some(exit_bar),
                                outgoing_s: exit.time,
                                incoming_bar: Some(entry_bar),
                                incoming_s: entry.time,
                                length_beats: length,
                                length_s: f64::from(length) * period,
                                tempo: TempoPlan::Synced {
                                    beats_ratio: 1.0,
                                    ramp_before_beats: clock
                                        .before
                                        .saturating_sub(passes * bar as u32),
                                    ramp_after_beats: clock.after,
                                },
                                pitch_shift_semitones: pitch,
                                params,
                                link: None,
                            },
                            cost,
                            parts,
                            b_free_from_s: b_free,
                            tempo_gap: None,
                        },
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_repeats_its_bar_then_runs_on_from_the_second() {
        let l = LoopSpan {
            looped: 16.0,
            release: 8.0,
            bar: 4.0,
        };
        let got: Vec<f64> = [0.0, 3.5, 4.0, 13.0, 15.9, 16.0, 17.0]
            .iter()
            .map(|&m| l.b_offset(m))
            .collect();
        let want = [0.0, 3.5, 0.0, 1.0, 3.9, 4.0, 5.0];
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-9, "{got:?}");
        }
    }

    #[test]
    fn a_tease_rises_and_falls_inside_its_span_only() {
        let t = TeaseSpan {
            from: -96.0,
            to: -64.0,
            b_from: 40,
            bar: 4.0,
        };
        assert_eq!(t.gain(-97.0, 0.5, 2.0), 0.0);
        assert_eq!(t.gain(-64.0, 0.5, 2.0), 0.0);
        assert_eq!(t.gain(-96.0, 0.5, 2.0), 0.0);
        assert!((t.gain(-80.0, 0.5, 2.0) - 0.5).abs() < 1e-9);
        assert!(t.gain(-95.0, 0.5, 2.0) < 0.5);
        assert!(t.gain(-65.0, 0.5, 2.0) < 0.5);
        assert!((t.b_beat(-80.0) - 56.0).abs() < 1e-9);
    }
}
