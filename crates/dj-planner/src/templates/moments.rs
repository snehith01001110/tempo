//! The big moments (TX-09): echo hold into a drop, reverb wash, roll into a drop, drop swap,
//! double drop and reset. Their intent, bar by bar, is on their [`TemplateKind`]s; here, when
//! a pair allows them and at what cost. All but the double drop are played at native speed,
//! so they work across a tempo or key gap: the across-the-gap alternatives to an echo-out.

use dj_core::analysis::EventKind;
use dj_core::music::KeyRelation;
use dj_core::transition::MomentParams;

use super::*;

/// The longest bar an echo hold may freeze, seconds: the engine's echo holds 8 s by default
/// (`engine.echo.max_delay_s`), and a bar this long is under 60 BPM.
const MAX_HOLD_BAR_S: f64 = 4.5;

/// A small cost of the riser form, under `variety.choice_margin`: the riser and plain forms
/// are near-equal, so the set's seed chooses between them and the riser plays about half the
/// time it may (it is the only sound not in a song; TX-09 uses it sparingly).
const RISER_COST: f64 = 0.01;

/// Whether B's next 8 s from `t` are at its body level (within
/// `planner.moments.strong_entry_lu`): a moment lands at full (S16 wants B's first bar within
/// 2 LU of its body).
fn at_full(b: &Prepared, t: f64, cfg: &PlannerConfig) -> bool {
    b.level_lu(t, t + LEVEL_SPAN_S)
        .is_some_and(|l| l >= -cfg.moments.strong_entry_lu)
}

/// Whether B's `entry` is strong enough for a moment to land on (TX-09): at B's body level,
/// and the hook or a drop starts there, or it is a trusted downbeat with drums after it.
fn strong(b: &Prepared, entry: &Point, cfg: &PlannerConfig) -> bool {
    let landing = entry.strong
        || (entry.bar.is_some()
            && meter_trusted(b, cfg)
            && entry.facts.is_none_or(|f| f.drums_after));
    landing && at_full(b, entry.time, cfg)
}

/// Whether the riser may play (`planner.moments.riser_min_style`): the forms to try.
fn riser_forms(cfg: &PlannerConfig) -> &'static [bool] {
    if cfg.variety.style + 1e-9 >= cfg.moments.riser_min_style {
        &[false, true]
    } else {
        &[false]
    }
}

/// The relative tempo gap after half and double matching, when both tempos are known.
fn tempo_gap(p: &PairInput<'_>, cfg: &PlannerConfig) -> Option<f64> {
    Some(match_tempo(p.a.bpm()?, p.b.bpm()?, &cfg.tempo).gap)
}

/// One option of an unsynced moment.
struct Unsynced<'e> {
    template: TemplateKind,
    exit: &'e Point,
    entry: &'e Point,
    /// What the move takes before the pivot, seconds of A (its spec's length).
    length_s: f64,
    /// A's time from which the move (and any riser) changes A.
    a_changes_s: f64,
    params: MomentParams,
}

/// Offers one unsynced moment (native speed on both sides, B landing at the pivot).
fn offer_unsynced(p: &PairInput<'_>, cfg: &PlannerConfig, o: Unsynced<'_>, out: &mut Best) {
    let Some(exit_bar) = o.exit.bar else {
        return;
    };
    let t = o.template;
    let base = cfg.templates.get(t).base;
    let moment = cue_cost(cfg, t, o.exit, o.entry) + misfit(cfg, p, t, o.exit, o.entry, None);
    let level = level_cost(cfg, p, o.a_changes_s, o.entry.time);
    let riser = if o.params.riser { RISER_COST } else { 0.0 };
    let spec = TransitionSpec {
        template: t,
        express: false,
        outgoing: p.a.id(),
        incoming: p.b.id(),
        outgoing_bar: Some(exit_bar),
        outgoing_s: o.exit.time,
        incoming_bar: o.entry.bar,
        incoming_s: o.entry.time,
        length_beats: o.params.beats,
        length_s: o.length_s,
        tempo: TempoPlan::Native,
        pitch_shift_semitones: 0,
        params: TechniqueParams {
            moment: Some(o.params),
            ..TechniqueParams::default()
        },
        link: None,
    };
    offer(
        out,
        cfg,
        p,
        Choice {
            risky: false,
            spec,
            cost: base + riser + moment + level + harmony(cfg, p, t, 0),
            parts: parts(
                base + riser,
                moment,
                0.0,
                level,
                harmony_parts(cfg, p, t, 0),
            ),
            b_free_from_s: o.entry.time,
            tempo_gap: None,
        },
    );
}

/// Offers the unsynced moments from A to B: echo hold, reverb wash, roll and reset at A's
/// exits onto B's strong entries; a drop swap from A's build onto B's drop.
pub(super) fn unsynced_moments(
    p: &PairInput<'_>,
    cfg: &PlannerConfig,
    exits: &[Point],
    entries: &[Point],
    out: &mut Best,
) {
    let mo = &cfg.moments;
    if !mo.enabled || p.express {
        return;
    }
    let (a, b) = (p.a, p.b);
    let Some(period) = a.beat_period() else {
        return;
    };
    let free = p.window.map_or(p.a_free_from_s, |(lo, _)| lo);
    let bar_s = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1))) * period;
    let riser_s = f64::from(mo.riser_beats) * period;
    let gap = tempo_gap(p, cfg);
    // A reset only across a large tempo gap, or onto a much calmer song (a wave's bottom).
    let reset = gap.is_some_and(|g| g > mo.reset_min_tempo_gap)
        || a.energy() - b.energy() >= mo.reset_min_energy_drop;
    // B's strong entries, and its drops (an energy event: its time holds even where the
    // downbeat vote is not decisive). The moments play at native speed and land where B's own
    // hit is (S16), so neither song's meter needs to be trusted.
    let b_period = b.beat_period().unwrap_or(period);
    let mut strong_entries: Vec<Point> = entries
        .iter()
        .filter(|e| e.bar.is_some() && strong(b, e, cfg))
        .cloned()
        .collect();
    for (bar, t) in drops_of(b, cfg, 0.0) {
        if strong_entries
            .iter()
            .all(|e| (e.time - t).abs() > b_period / 2.0)
        {
            strong_entries.push(Point {
                strong: true,
                facts: facts(b, cfg, bar),
                ..Point::plain(Some(bar), t, 1.0)
            });
        }
    }
    for exit in exits.iter().filter(|x| x.bar.is_some()) {
        let ok = |template: TemplateKind, from: f64| exit.fits(template) && from >= free - EPS_S;
        for entry in &strong_entries {
            let mut each = |template: TemplateKind, length_s: f64, params: MomentParams| {
                let changes = exit.time - length_s;
                let from = if params.riser {
                    changes.min(exit.time - riser_s)
                } else {
                    changes
                };
                if entry.fits(template) && ok(template, from) {
                    offer_unsynced(
                        p,
                        cfg,
                        Unsynced {
                            template,
                            exit,
                            entry,
                            length_s,
                            a_changes_s: changes,
                            params,
                        },
                        out,
                    );
                }
            };
            if bar_s <= MAX_HOLD_BAR_S {
                for &beats in &mo.hold_beats {
                    // The filled bar and the beat before it, where A's low end leaves.
                    let hold_s = f64::from(beats) * period;
                    if exit.time - hold_s - bar_s - period < free - EPS_S {
                        continue;
                    }
                    for &riser in riser_forms(cfg) {
                        each(
                            TemplateKind::EchoHold,
                            hold_s,
                            MomentParams {
                                beats,
                                riser,
                                ..MomentParams::default()
                            },
                        );
                    }
                }
            }
            for &beats in &mo.wash_beats {
                each(
                    TemplateKind::ReverbWash,
                    f64::from(beats) * period,
                    MomentParams {
                        beats,
                        ..MomentParams::default()
                    },
                );
            }
            for &beats in &mo.roll_beats {
                for &gap_beats in &mo.roll_gap_beats {
                    for &riser in riser_forms(cfg) {
                        each(
                            TemplateKind::RollDrop,
                            f64::from(beats) * period,
                            MomentParams {
                                beats,
                                gap_beats,
                                riser,
                                ..MomentParams::default()
                            },
                        );
                    }
                }
            }
            if reset {
                for &beats in &mo.reset_beats {
                    for spin_back in [false, true] {
                        each(
                            TemplateKind::Reset,
                            f64::from(beats) * period,
                            MomentParams {
                                beats,
                                spin_back,
                                ..MomentParams::default()
                            },
                        );
                    }
                }
            }
        }
    }
    drop_swap(p, cfg, gap, out);
}

/// Where A may first be left (TX-05's rules when they apply to A, else `exit_from_fraction`).
fn leave_from(p: &PairInput<'_>, cfg: &PlannerConfig) -> f64 {
    let (start, end) = p.a.audible();
    let free = p.window.map_or(p.a_free_from_s, |(lo, _)| lo);
    let from = if p.a.dj_points(&cfg.points) {
        exit_from(p, cfg)
    } else {
        start + cfg.selection.exit_from_fraction * (end - start)
    };
    from.max(free)
}

/// A's drops that a build leads into (AN-02), from where A may be left: (bar, time).
fn built_drops(p: &PairInput<'_>, cfg: &PlannerConfig) -> Vec<(i32, f64)> {
    let a = p.a;
    let tol = a.beat_period().unwrap_or(0.5) / 2.0;
    let from = leave_from(p, cfg);
    let (_, end) = a.audible();
    a.events()
        .iter()
        .filter(|e| e.kind == EventKind::Drop && e.start_s >= from - EPS_S && e.start_s < end)
        .filter(|d| {
            // A build up to the drop (its end may run a little past the drop's hit).
            a.events().iter().any(|e| {
                e.kind == EventKind::Build && e.start_s < d.start_s && e.end_s >= d.start_s - tol
            })
        })
        .map(|d| (d.start_bar, on_beat(a, d.start_s)))
        .collect()
}

/// `t` moved to the nearest beat of `t`'s song (a drop's time is an energy event's: the beat
/// carries the hit).
fn on_beat(t: &Prepared, at: f64) -> f64 {
    t.beat_index_at(at)
        .and_then(|j| t.beat_time(j.round()))
        .unwrap_or(at)
}

/// B's drops at its body level with enough of B after them
/// (`points.late_entry_min_remaining_s`): (bar, time).
fn drops_of(b: &Prepared, cfg: &PlannerConfig, after_s: f64) -> Vec<(i32, f64)> {
    let (start, end) = b.audible();
    b.events()
        .iter()
        .filter(|e| e.kind == EventKind::Drop && e.start_s >= start - EPS_S)
        .map(|d| (d.start_bar, on_beat(b, d.start_s)))
        .filter(|&(_, t)| end - t >= cfg.points.late_entry_min_remaining_s.max(after_s))
        .filter(|&(_, t)| at_full(b, t, cfg))
        .collect()
}

/// A's facts at its `bar`, when TX-05's rules apply to it.
fn facts(t: &Prepared, cfg: &PlannerConfig, bar: i32) -> Option<Facts> {
    if !t.dj_points(&cfg.points) {
        return None;
    }
    t.mix_map()?
        .points
        .iter()
        .find(|m| m.bar == bar)
        .map(|m| Facts::of(m, false))
}

/// Offers drop swaps: a cut from A's drop downbeat (a build leading into it) onto B's drop.
fn drop_swap(p: &PairInput<'_>, cfg: &PlannerConfig, gap: Option<f64>, out: &mut Best) {
    let mo = &cfg.moments;
    if gap.is_none_or(|g| g > mo.drop_swap_max_gap) {
        return;
    }
    let (a, b) = (p.a, p.b);
    let Some(period) = a.beat_period() else {
        return;
    };
    let riser_s = f64::from(mo.riser_beats) * period;
    let free = p.window.map_or(p.a_free_from_s, |(lo, _)| lo);
    let xf = cfg.transitions.cut_crossfade_max_ms / 1e3;
    for (a_bar, a_t) in built_drops(p, cfg) {
        let exit = Point {
            facts: facts(a, cfg, a_bar),
            ..Point::plain(Some(a_bar), a_t, 1.0)
        };
        for (b_bar, b_t) in drops_of(b, cfg, 0.0) {
            let entry = Point {
                strong: true,
                facts: facts(b, cfg, b_bar),
                ..Point::plain(Some(b_bar), b_t, 1.0)
            };
            for &riser in riser_forms(cfg) {
                let from = if riser { a_t - riser_s } else { a_t - xf };
                if from < free - EPS_S {
                    continue;
                }
                offer_unsynced(
                    p,
                    cfg,
                    Unsynced {
                        template: TemplateKind::DropSwap,
                        exit: &exit,
                        entry: &entry,
                        length_s: xf,
                        a_changes_s: a_t - xf,
                        params: MomentParams {
                            riser,
                            ..MomentParams::default()
                        },
                    },
                    out,
                );
            }
        }
    }
}

/// Offers double drops (synced): A's drop and B's drop on the same downbeat, both playing for
/// 8 or 16 bars with B's bass, then A leaves. `ratio` and `gap` are the pair's tempo match.
pub(super) fn double_drop(
    p: &PairInput<'_>,
    cfg: &PlannerConfig,
    ratio: f64,
    gap: f64,
    out: &mut Best,
) {
    let mo = &cfg.moments;
    if !mo.enabled || p.express || (ratio - 1.0).abs() > 1e-6 || gap > mo.double_drop_max_gap {
        return;
    }
    let (a, b) = (p.a, p.b);
    if !meter_trusted(a, cfg) || !meter_trusted(b, cfg) {
        return;
    }
    // The notes fit: the keys (as A plays) the same, adjacent or relative.
    let fits = match (shifted(a.key(), p.a_pitch), b.key()) {
        (Some((ka, _)), Some((kb, _))) => ka.relation(kb) != KeyRelation::Clash,
        _ => false,
    };
    let (Some(bar_a), Some(bar_b), Some(period)) = (
        a.grid().map(|g| g.beats_per_bar.max(1)),
        b.grid().map(|g| g.beats_per_bar.max(1)),
        a.beat_period(),
    ) else {
        return;
    };
    if !fits || bar_a != bar_b {
        return;
    }
    let template = TemplateKind::DoubleDrop;
    for (a_bar, a_t) in built_drops_or_any(p, cfg) {
        let Some(a0) = a.downbeat_index(a_bar) else {
            continue;
        };
        let exit = Point {
            facts: facts(a, cfg, a_bar),
            ..Point::plain(Some(a_bar), a_t, 1.0)
        };
        for &bars in &mo.double_drop_bars {
            let length = bars * u32::from(bar_a);
            for (b_bar, b_t) in drops_of(b, cfg, f64::from(length) * period) {
                let Some(b0) = b.downbeat_index(b_bar) else {
                    continue;
                };
                let Some(clock) =
                    SyncClock::new(a, a0, b, b0, 1.0, length, cfg.tempo.ramp_max_change_per_bar)
                else {
                    continue;
                };
                if clock.max_deviation > stretch_limit(p, cfg, a_t, b_t) {
                    continue;
                }
                let (Some(a_end), Some(a_ramp), Some(b_free)) = (
                    a.beat_time(a0 as f64 + f64::from(length)),
                    clock.a_ramp_start(a),
                    clock.b_native_from(b),
                ) else {
                    continue;
                };
                if a_ramp < p.a_free_from_s - EPS_S
                    || a_end > a.audible().1 + EPS_S
                    || b_free > b.audible().1
                {
                    continue;
                }
                let entry = Point {
                    strong: true,
                    facts: facts(b, cfg, b_bar),
                    ..Point::plain(Some(b_bar), b_t, 1.0)
                };
                let base = cfg.templates.get(template).base;
                let moment = cue_cost(cfg, template, &exit, &entry)
                    + misfit(cfg, p, template, &exit, &entry, Some(a_end));
                let overlap = body_cost(cfg, p, &exit, &entry);
                // A leaves over the last bar (it plays its drop at full until then).
                let a_fade = a
                    .beat_time(a0 as f64 + f64::from(length - u32::from(bar_a)))
                    .unwrap_or(a_end);
                let level = level_cost(cfg, p, a_fade, b_free);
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
                            outgoing_bar: Some(a_bar),
                            outgoing_s: a_t,
                            incoming_bar: Some(b_bar),
                            incoming_s: b_t,
                            length_beats: length,
                            length_s: f64::from(length) * period,
                            tempo: TempoPlan::Synced {
                                beats_ratio: 1.0,
                                ramp_before_beats: clock.before,
                                ramp_after_beats: clock.after,
                            },
                            pitch_shift_semitones: 0,
                            params: TechniqueParams {
                                moment: Some(MomentParams {
                                    beats: length,
                                    ..MomentParams::default()
                                }),
                                ..TechniqueParams::default()
                            },
                            link: None,
                        },
                        cost: base + moment + overlap + level + harmony(cfg, p, template, 0),
                        parts: parts(
                            base,
                            moment,
                            overlap,
                            level,
                            harmony_parts(cfg, p, template, 0),
                        ),
                        b_free_from_s: b_free,
                        tempo_gap: None,
                    },
                );
            }
        }
    }
}

/// A's drops from where it may be left, whether or not a build leads into them (a double
/// drop needs A's drop, not its build).
fn built_drops_or_any(p: &PairInput<'_>, cfg: &PlannerConfig) -> Vec<(i32, f64)> {
    let a = p.a;
    let from = leave_from(p, cfg);
    let (_, end) = a.audible();
    a.events()
        .iter()
        .filter(|e| e.kind == EventKind::Drop && e.start_s >= from - EPS_S && e.start_s < end)
        .map(|d| (d.start_bar, on_beat(a, d.start_s)))
        .collect()
}
