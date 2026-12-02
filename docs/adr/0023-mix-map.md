# ADR 0023: The mix map

Status: Accepted (2026-12-01).

## Context

The planner chose exits and entries from cue scores that favoured late, quiet exits and early,
quiet entries. On pop songs those are fade-outs and sparse intros, and the baseline audit found
holes in two thirds of real transitions (`docs/acceptance/m8.md`). To place a transition where
both songs are at full level, the planner needs to know, beat by beat, how loud each song is,
where drums and pitched parts play, and how the song opens and ends. The plan (TR-08) asks for
this with stems; stems wait on the owner (TR-07), and level, drums and endings do not need them.

## Decision

- **A mix map is stored with every analysis that has a grid** (`TrackAnalysis::mix_map`):
  - body level: what the song sounds like when it is going: the 70th percentile of its
    short-term loudness, or its integrated loudness if higher (integrated loudness gates
    quiet stretches out; a DJ tool with long kick-only intro and outro and breakdowns puts its
    70th percentile in them, 10 dB below its drops);
  - loudness and low-band level for every beat, from momentary loudness (now measured every
    0.1 s with the rest of the loudness) and the analysis low band;
  - how it opens: beatless, drums only, or full band;
  - where the drums start;
  - how it ends: a recorded fade-out and where it starts, a quiet outro, or a cold ending;
  - mix points: every section start and every four bars inside a section, each with the level
    of the 2 bars before and the 4 bars after (relative to body level), whether drums play
    before and after, whether something pitched plays after, the low band after, and whether
    the point is inside a fade-out.
- **Definitions:**
  - drums play where at least 60 % of the grid's beats land on a strong attack (the
    periodicity-based "has a beat" flag misses drums on real music);
  - something is pitched where the harmonic share of the energy is at least 0.35 (drums alone
    measure 0.13 to 0.19 on the fixtures, any bass or chords 0.5 and up);
  - a fade-out is a ramp: the best flat-then-ramp fit of the last minute's level gives a knee
    held near body level, after which the level falls along a line in dB (fit 0.75 or better,
    0.5 dB/s or faster, for 4 s or longer), at least 20 dB to the last second, and gradually
    (a quarter of the fall in the first half; a final hit with its reverb falls at the end);
  - a quiet outro is a last section 6 LU or more below body level without such a ramp.
  These thresholds are analysis parameters (`analysis.mix_map`), so they key the cache.
- **Stems add to it, they do not replace it**: per-beat stem levels, vocal lines and the
  vocal-first intro arrive with TR-07.

## Consequences

- On the fixtures every fade-out starts within a bar of the truth, and endings and intros are
  right (`crates/dj-analysis/tests/mix_map.rs`).
- Analyses made before it have no mix map (`None`) and are redone (analyzer version 5; 6 for
  the body level of songs with long quiet stretches).
- The planner reads it from TR-09 on; until then it changes nothing audible.
