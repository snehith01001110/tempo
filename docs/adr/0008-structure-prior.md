# ADR 0008: Phrase lengths are a prior, not a rule

Status: Accepted (2026-11-30)

## Context

The brief asked for section boundaries snapped to multiples of 8 bars. Real music has 4-bar
sections, 2-bar tags and pickups before bar 1, so a hard 8-bar rule would put boundaries in the
wrong place.

## Decision

- Section boundaries always sit on downbeats.
- Lengths that are multiples of 8 or 4 bars, counted from the previous boundary, are preferred
  through a prior (`analysis.structure.prior_multiple_of_8`, `prior_multiple_of_4`,
  `prior_other`) that weights the novelty curve. They are not required.
- Pickup beats before bar 1 belong to bar 0 and do not shift the bar numbering.
- Inside a long section, phrase starts are counted every `analysis.structure.phrase_bars`
  (default 8) from the section start. The planner aligns transitions to section starts and
  these phrase starts.

## Consequences

- Fixture `irregular_structure_124` (one-beat pickup, a 4-bar section, a 2-bar tag) must have
  its boundaries found where they are, not rounded to 8.
- The planner cannot assume phrase lengths; it reads them from the analysis.
