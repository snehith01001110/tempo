# ADR 0033: Techniques with parameters, variety and pacing (amends 0014, 0022)

Status: Accepted (2026-12-03, M10 TX-02; variety and pacing: TX-03)

## Context

Until M10 a transition was one of seven templates with fixed shapes: every echo-out had the
same delay and feedback, every filter fade swept the same way, every blend swapped its bass
from the middle. On the owner's music three transitions in four were an echo-out or a cut, each
identical to the last ("boring or samey", `docs/m10/plan.md` section 1). The audit special-cased
the cut as the one technique that declares a drop (`dj-audit` `run.rs`).

## Decision

**A technique is a family with parameters.** `TemplateKind` is the family (the name is kept so
records written before still load; `TemplateKind::name` is the wire name). `TransitionSpec`
gains `params: TechniqueParams`, each field set only for the families it belongs to and absent
in old records, where it means the value the family had fixed before (`#[serde(default)]`):

| Family | Parameter | Grid (`planner.transitions`) |
|---|---|---|
| Blend with bass swap, tempo ride (32 beats or more) | where the bass changes hands: from a quarter, half or three quarters of the overlap, the first bar from there where B carries the mix | `bass_swap_points` |
| Echo-out | delay ½, ¾ or 1 beat; tail of 1 or 2 bars, after which the feedback closes over one beat; the feedback chosen so the repeats fall by `echo_tail_decay_db` (30 dB) over the tail | `echo_delays_beats`, `echo_tail_bars`, `echo_tail_decay_db` |
| Filter fade | which song is swept (A's low-pass closing, B's high-pass opening, or both) and the swept filters' resonance (Q 0.707 or 1.4) | `filter_sweeps`, `filter_resonances` |
| Cut on the one | 0 or 1 beat of silence before B lands | `cut_gap_beats` |
| Every family | length (blends 16, 32, 64; quick blends 8, 16; ride 16, 32; fades 8 to 32) | as before |

The grids live in `planner.transitions` beside the lengths that already were there, not in the
per-family cost table: one place for every grid, and existing configuration files keep
working. The per-family table `planner.templates` keeps each family's base cost and tonal
overlap and gains its **wow** value (0..1; used from TX-03).

**Choosing parameters** is by predicted cost alone in TX-02: every grid point is enumerated with
every exit and entry and the predictor (TX-01) models each parameter (the swap point, the
echo's delay, feedback and tail, which filter sweeps, the cut's gap; a resonance's peak is not
modelled: it sits at the moving cutoff, mostly in what is being taken away). The predictor now
fades A in a filter fade from the midpoint whatever is swept, as compile always did.

**Declarations** are part of every family (`TemplateKind::declarations`, also on the spec and
on each `PlacedTransition`): whether it contains a build (exempt from S4) and whether it
contains a moment landing at the pivot (S2's drop allowance; S16 judges the landing). The cut
on the one declares a moment; no family of today declares a build. The audit reads the
declarations instead of naming the cut. Because a declared moment is judged by S16, the planner
predicts it: a moment onto a first bar more than `impact_first_bar_lu` (2 LU) below the incoming
body, or without its bass back within a beat (`impact_bass_db`, 6 dB), pays the predicted gate
cost.

**Variants.** `TransitionSpec::variant` names the family, length and parameters
(`echo_out/4/echo-0.75b-2bar`); the set scorecard's V2 and the planner's variety (TX-03) use
it.

**Clip roles are not added yet.** Every family of today plays two clips, outgoing and incoming.
Roles (tease, acapella, loop) arrive with the clips that need them (EN-02) rather than as an
unused field now.

**The express (skip) variants keep their fixed shapes** (`params` absent): the short echo and
the fixed filter rule, so skip behaves as before.

## Consequences

- Records, replay and the feedback benchmark load records from before: absent parameters play
  as they did. `PLANNER_VERSION` is 3.
- More options per pair (about three times as many to predict); measured in TX-02's record.
- A cut now has to land: cuts into quiet first bars are priced like any other predicted gate
  failure.
