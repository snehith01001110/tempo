# ADR 0053: Big moments

Status: Accepted (2026-12-04). M10 TX-09. Extends ADR 0022 (the scorecard), ADR 0025 (warp
jumps), ADR 0033 (families and variants), ADR 0050 (late entries onto a drop for a moment).

## Context

EN-03 gave the engine an echo hold, a master reverb send, a varispeed lane and a master
riser; AN-02 labels drops and builds. Nothing planned them. Across a tempo or key gap the
planner had the echo-out and the cut and little else, so on real music the echo-out carried
close to half of a set (V1 47.9 % at style 0.5, TX-08's run) and few families were heard in a
window (V3 2).

## Decision

**Six families** (`TemplateKind::EchoHold`, `ReverbWash`, `RollDrop`, `DropSwap`,
`DoubleDrop`, `Reset`). Each states its intent bar by bar in its doc comment, and each
declares a moment: B lands at the pivot on its downbeat, which S16 judges. Their parameters
are `TechniqueParams.moment` (`MomentParams`: beats, silence before the one, riser,
spin-back) and `planner.moments`; the variant names them (`/moment-8/silence-1/riser`).

- **Echo hold into a drop.** A's last bar fills the echo (one bar of delay, no feedback; A's
  low end leaves over the beat before it), then A's dry signal stops and the echo holds that
  bar for `hold_beats` until the pivot, where it is cut and B lands.
- **Reverb wash.** Over `wash_beats` A's reverb send rises to `wash_send` while its fader
  eases to `wash_dry`; on the pivot the fader closes and the tail rings under B (the
  engine's decay, `engine.reverb.decay_s`).
- **Roll into a drop.** From the roll's first downbeat A jumps back after each loop, the loops
  halving (a bar, 2, 1, ½, ½ beats over 8 beats; 2, 1, ½, ½ over 4), under a high-pass rising
  to `roll_highpass_hz`, optionally silent over the last beat (`roll_gap_beats`; off by
  default: B out of a silent beat rises 30 dB or more, beyond S2's moment allowance, and the
  prediction refuses it).
- **Drop swap.** A cut without a gap from A's drop downbeat, where a build leads into it, onto
  B's drop: B's drop lands where A's would have.
- **Double drop.** Synced at a ratio of 1 (tempo gap at most `double_drop_max_gap`, keys the
  same, adjacent or relative, one beats-per-bar, both meters trusted): B lands on its drop at
  full, A's drop plays under it at `double_drop_level` without its low end (one bass: B's)
  for 8 or 16 bars, then A fades over the last bar.
- **Reset.** A brake (the rate falls to 0 over 1 or 2 beats) or a spin-back (the rate pulled
  to `spin_back_rate` over a quarter beat while the fader closes); B lands after it.

All but the double drop play at native speed, so they are the across-the-gap alternatives to
an echo-out.

**Where they land.** A moment lands only on an entry of B at its body level (B's next 8 s
within `strong_entry_lu` of its body: S16 asks B's first bar within 2 LU), and the entry is
the hook or a drop, or a trusted downbeat with drums after it. B's drops (an energy event) are
entries for a moment even where B's downbeat vote is undecided: the moment lands on B's own
hit (S16 measures B's attack against the pivot), not on a bar the grid guesses. Only the
double drop needs both meters trusted.

**Restraint.**
- The riser (band-passed noise on the master, `riser_beats` before the one, sweeping
  `riser_from_hz` to `riser_to_hz`) is offered only for the echo hold, the roll and the drop
  swap, only at `variety.style >= riser_min_style` (0.5), at `riser_under_db` (15 dB) under
  A's body level (RMS), so never louder than 12 dB under the mix; it costs 0.01 more than the
  same moment without it, inside `choice_margin`, so the seed chooses between them.
- A reset is offered only across a tempo gap over `reset_min_tempo_gap` (15 %) or onto a song
  at least `reset_min_energy_drop` calmer (a wave's bottom), and plays at most once in
  `variety.reset_window` (10) transitions: within that window the choice refuses it while
  anything else is offered, and the variety cost and `breaks_variety` count it like a moment
  over budget.
- A moment counts in full against the moment budget (V4, ADR 0033). Until a window's worth
  of transitions has played, the budget is the share of those played: a set no longer opens
  on two moments, which put a 14-transition set at 6 moments (43 %) once moments were
  plentiful.
- The same big moment again within `moment_window` costs `family_penalty` in full (the
  repetition term's own window is 4 and decays): a room remembers a trick, and without it
  the roll and the wash took turns in every moment slot and the set's range fell (V3).

**The prediction** models each: the held bar as an extra source from the hold's start; the
reverb tail as A's above-bass power at the send, falling 60 dB over the decay; the roll's
loops and high-pass; the brake's and the spin-back's positions and the level following the
rate; the double drop's A at its level without its low band. The riser is not modelled (15 dB
under A).

**Two readings in the audit change**, for these families only in effect:
- S10 (phrase) reads where the outgoing song is at the pivot counting through its jumps
  (`WarpMap::played_at`), so a roll is left where the unrolled song would be. A clip without
  jumps reads as before.
- S3 (exit) of a double drop reads the mix over the 8 s before A's fade
  (`TransitionMeasure.exit_s`): A is not left in the breakdown before both drops, and A alone
  is held down and without its low end by design.

**V8** counts the drop swap, the double drop, the roll and the echo hold as wows (the plan's
"roll or freeze"). The cause table names what a pair lacks for each family: no strong entry,
no drop (or no build into one), a tempo gap, no gap to reset.

## Consequences

- The planner version is 12.
- `edm_drop_128`'s sung hook is 15 dB above its drops, so its body is the hook and no moment
  lands on its drops; its instrumental takes them. Its downbeat vote with DSP beats is
  undecided (meter confidence about 0.13): no double drop, and S10 reads its phrases two beats
  off the labelled drop, which the drop swap test records.
- A skip that cuts a moment short fades its riser over the cut.
