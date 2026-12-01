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

## Implementation (M1)

Bar features describe instrumentation, not pitch: onset flux and energy share in four broad
bands, loudness, low-band energy, onset density and attacks per band on the sixteenth-note grid.
Chord changes inside a section must not look like structure:

- Long sections: a two-sample contrast over 4-bar blocks (change of block means against
  within-block variance), so a chord cycle inside a block is discounted.
- Short sections (tags, 4-bar breaks): a 2-bar checkerboard on the self-similarity matrix,
  counted only where it stands out from nearby same-parity bars and from the track's own
  short-kernel noise.
- Boundaries are chosen by dynamic programming with the 8/4/other-bar prior. The short scale
  is normalized to its maximum but never past `structure.novelty_floor`, so a one-section track
  is not stretched into sections.

## Consequences

- Fixture `irregular_structure_124` (one-beat pickup, a 4-bar section, a 2-bar tag) must have
  its boundaries found where they are, not rounded to 8.
- The planner cannot assume phrase lengths; it reads them from the analysis.
