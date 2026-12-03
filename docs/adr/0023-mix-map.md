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
    periodicity-based "has a beat" flag misses drums on real music), **or** (amended in M10,
    GW-02), whatever the grid says, where the attack strength repeats at a beat period and
    the low band is within 25 dB of its body level. A grid on the wrong tempo or half a beat
    off (the DSP tracker on `swing_96` and `hiphop_cold_90`) puts its beats between the
    attacks and called those drum intros beatless; the pulse needs no grid, and the low-band
    condition keeps a hats-and-chords intro beatless (analyzer version 8);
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

## How the planner uses it (TR-09, TR-10)

- **Mix points.** Exits are the mix map's phrase starts from halfway through the outgoing
  song (`planner.selection.exit_from_fraction`), never inside a fade-out; entries are its
  phrase starts in the first 40 % of the incoming song. The best eight of each
  (`planner.transitions.mix_point_candidates`, ranked by level and position) are tried with
  every technique. Songs without a mix map keep the cues.
- **Prediction.** For every option the planner predicts the mix's momentary loudness through
  the transition from the two songs' momentary loudness and the technique's gain automation
  (`dj-planner/src/predict.rs`: the cut, the echo and its repeats, equal-power fades, the
  blend's rise, swap and fade, and compile's rule that holds the outgoing song up while the
  incoming one is too quiet), and from it S1 and S2 with the audit's definitions. Filters and
  EQ are not modelled.
- **Cost.** Each option pays for its predicted hole beyond 2.5 LU and jump beyond 3.5 dB
  (7 dB for a cut), and for leaving the outgoing song, or landing on the incoming one, more
  than 3 LU below body level over 8 s (`planner.selection`).
- **Resolution.** The analysis keeps the loudness of every 100 ms block as well as the 400 ms
  momentary series, and the prediction builds the mix from the blocks actually played: a
  half-second break just before a cut, or the near-silence at the head of an entry, would
  otherwise be smeared over by audio that never plays (analyzer version 7).
- **Filter fades** start the incoming song on one of its phrase starts, and hand the low end
  over at their midpoint (a low-pass keeps the outgoing bassline; without the swap both
  basslines played to the end).
- **Interludes.** The planner never chooses a track shorter than 35 % of the library's median
  (`planner.sequencing.min_track_fraction`); requests may still name one.
- **Checked.** Compile records each transition's prediction; the audit compares it with what it
  measures (S15, p90 error at most 1.5 LU and 1.5 dB), and the M8 acceptance test asserts it.

## Consequences

- On the fixtures every fade-out starts within a bar of the truth, and endings and intros are
  right (`crates/dj-analysis/tests/mix_map.rs`).
- Analyses made before it have no mix map (`None`) and are redone (analyzer version 5; 6 for
  the body level of songs with long quiet stretches).
- The planner reads it from TR-09 on; until then it changes nothing audible.

## Amendment (M10, AN-01): band levels, repetition, half-phrase points

- **Band levels per beat.** Each beat's loudness in the engine EQ's three bands
  (`beat_band_lufs`: low below 250 Hz, mid, high above 4 kHz), measured at the file's own rate
  through the engine's own isolator (`dj_dsp::Isolator`) after K-weighting, both channels
  summed, as the file decodes (1 ms blocks; a beat's span starts 10 ms before its grid time
  so its attack is inside it). The crossovers are analysis settings (`analysis.mix_map.band_low_mid_hz`,
  `band_mid_high_hz`, they key the cache) and the configuration is refused unless they equal
  `engine.eq`, so a predicted EQ kill is the kill the engine plays. On the fixtures the levels
  agree with the stems split by the same crossovers within 1 dB.
- **Repetition.** The bar similarity that sections are found from is kept as a group per bar
  (`TrackAnalysis::repetition`): sections compared bar by bar in step join the group of the
  most similar earlier section at a mean similarity of 0.5 or more
  (`analysis.structure.repeat_min_similarity`); each bar's closeness is its similarity to the
  same bar of the closest other occurrence. Hooks (AN-04) and teases (TX-08) read it.
- **Half-phrase points.** Points four bars into an eight-bar phrase stay in the map, marked
  `half_phrase`; the planner still uses phrase starts only until TX-02 decides which
  techniques may use them.
- **Drums need a low band.** Strong attacks on the grid's beats count as drums only where the
  low band sounds (as the pulse test already required): rhythmic syllables or hats over chords
  land on the beats too. The surfaced fields (drums before and after, pitched content, low band
  after, where drums start, quiet outro) are tested against the fixture truth.
- Analyzer version 9.
