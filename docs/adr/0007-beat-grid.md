# ADR 0007: Beat-grid policy

Status: Accepted (2026-11-30)

## Context

Most blends happen over kick-only intros and outros, exactly where a beat tracker has the least
downbeat evidence. Real tracks have breakdowns and beatless intros, tempo-octave ambiguity
(85 vs 170 BPM), and kick sounds from sharp clicks to soft thuds. The smoke test in ADR 0005
showed each of these problems on the fixtures.

## Decision

1. **Downbeat phase is decided once per track.** Every bar votes for a phase, weighted by its
   downbeat evidence. Bars below `analysis.meter.min_bar_confidence` do not vote. The winning
   phase is applied to the whole grid, including kick-only sections where the tracker is unsure.
   A weak vote (margin below `analysis.meter.min_vote_margin`) gives low `meter_confidence`. A
   track that cannot be barred in 4 also gets low `meter_confidence`. Low meter confidence means
   unsynced transitions only.
2. **The grid is continuous.** Beats without an onset (breakdowns, beatless intros, quiet
   passages) are not dropped. They get zero weight in the line fit and their times are
   interpolated or extrapolated from the fitted segments. Each beat stores its weight.
3. **Tempo octave.** Half and double tempo are checked against the audio evidence, with a
   configurable log-normal prior centred at 120 BPM to break ties. When the other octave's
   evidence is close (`analysis.tempo.alternate_tempo_min_ratio`), it is stored as `alt_bpm` and
   the planner considers it.
4. **Attack invariance.** Refined beats must land at the same point of the attack regardless of
   the drum sound. A constant offset is harmless; one that depends on the kick is not. Fixtures
   `kick_sharp_126` and `kick_soft_126` share a grid and differ only in attack. M1 asserts that
   their refined beats agree. Reports always give the signed mean error as well as the maximum.
5. **Model choice.** The full Beat This! model is the default when present; the small model is
   for CI and fallback (ADR 0005).
6. **Fixture policy.** Fixtures describe music as it exists. They are never changed to make an
   analyzer pass. The kick-only fixture stays.

## Consequences

- M1 acceptance compares against fixture ground truth with these rules: beats within 5 ms
  (maximum over the fitted region, plus signed mean and p95 reported), BPM within 0.1%, correct
  downbeat phase where the meter is determinable, and low `meter_confidence` where it is not
  (`kick_only_128`, `waltz_3_4_120`).
- `dj analyze --report` writes a click-overlay WAV per track (clicks on beats, accented
  downbeats, a tone at phrase boundaries) for checking real music by ear.
