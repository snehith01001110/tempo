# ADR 0025: Loops and jumps inside a clip; stem-source clips, varispeed and effects

Status: Accepted (2026-12-03) for loops and jumps (EN-01). Stem-source clips (EN-02) and
effects (EN-03) extend this record when they land. Amends ADR 0010 (the timeline format),
ADR 0013 (the stretch path) and ADR 0015 (the live session).

## Context

A DJ loops: a bar of the outgoing song under a rising filter (a loop-out), the same bar
halved and halved again (a roll into a drop), a beat of the incoming song to make an intro it
never had (a loop-in), a hook teased under the other song. None of it could be written:
ADR 0010 required a warp map's anchors to strictly increase in both output and source, so a
clip could not go back. Chaining clips of the same track was the other way out, and TR-12
(M8) named both. A new clip starts afresh in the deck: the stretcher is reset and re-seeked,
the filters and the echo are cleared. At every wrap that is a click and a lost echo tail.

## Decision: jumps in the warp map (EN-01)

1. **A jump is an anchor.** `WarpAnchor` gains an optional `jump_to` (source frame). The
   segment arriving at a jump anchor ends at its `source_frame`; the segment leaving it starts
   at `jump_to`. Output time strictly increases at every anchor, as before; the source may
   move anywhere, but only at an anchor marked as a jump. A loop is a jump back to the loop's
   start at the end of each pass but the last; a roll is a run of shorter and shorter loops.
   `WarpAnchor::new` and `WarpAnchor::jump` build them. `WarpMap::source_at` gives the source
   frame (the frame jumped to from the jump's own output sample on) and `WarpMap::played_at`
   the continuous count described in 3.
2. **Validation** (`Timeline::validate`): no jump on a map's first or last anchor; `jump_to`
   finite and non-negative; within each segment the source strictly increases and the ratio
   stays inside the engine's limits, exactly as before; at most `TimelineLimits::max_jumps`
   (128) jumps per clip; at least `min_jump_spacing_ms` (20 ms) of output between a clip's
   start and its first jump and between two jumps, so at the slowest ratio (0.5) there are at
   least 10 ms of source for the crossfade. Deck ownership and every lane rule are unchanged.
3. **The deck plays one continuous signal.** It follows the *played* position: source frames
   played since the clip's first anchor, counted through jumps (plus that anchor's frame). It
   only increases, so the bypass path, the stretcher's input cursor, its lead and its drift
   check (ADR 0013) all work in it unchanged, and nothing is reset at a jump: not the
   stretcher, not the isolator, the filters or the echo. Only the reader turns a played
   position into a source frame. `prepare` (off the real-time thread) works out each clip's
   jump table; the render thread does two binary searches in a table of at most 128 entries
   and allocates nothing.
4. **The crossfade ends on the jump.** For `engine.stretch.jump_crossfade_ms` (8 ms by default,
   1 to 10) of source before a jump, the reader reads both the old position (running on to
   the frame the jump leaves) and the new one (running up to the frame it lands on), with
   equal-power gains (cos, sin). At the jump the new position plays alone, so the beat jumped
   to arrives with its attack whole, and the old position never reads past the jump's
   `source_frame`. Equal power because the two sides of a loop are different moments of the
   music, mostly uncorrelated. On a correlated tone the sum can rise up to 3 dB or dip for a
   few milliseconds; on music, measured below, no seam rises.
5. **Live and offline stay identical.** The planner writes every jump into the timeline in
   advance; the engine does the same arithmetic live and offline (tested sample for sample).
6. **The format stays version 1.** `jump_to` is optional and skipped when absent, so every
   existing timeline means what it meant and serializes to the same text
   (`schemas/examples/timeline-blend.json` is unchanged). A build without jumps rejects a
   timeline with one (`deny_unknown_fields`), which is the failure wanted.
   `schemas/examples/timeline-loop.json` shows a bar looped four times and a roll.

### What it amends

- **ADR 0010:** "strictly increasing in both coordinates" becomes "strictly increasing in
  output; in source within each segment, from the segment's start (`jump_to` at a jump)".
- **ADR 0013, rule 5:** a jump marked in the warp map is not a source jump: the stretcher's
  cursor never moves backwards and there is no re-seek. An unmarked change of source position
  between timeline revisions still re-seeks and counts in `Engine::stretcher_resyncs`.
- **ADR 0015:** a revision that keeps a playing clip (same track, same start on the same deck)
  must keep the clip's jumps before its `start_sample`. Changing them moves the played
  position under the deck, which then re-seeks (counted) instead of failing. The planner will
  first write jumps in TX-08 and TX-09; keeping the past fixed is its rule there.

### Measuring the seam (S17)

The audit's S17 (ADR 0022, GW-03) reads the energy in the 5 ms around a seam against the 50 ms
before it. A loop jumps on a beat, and a beat's attack right after the seam would read as a
rise however clean the jump. S17 is therefore measured at the middle of the crossfade (half
the crossfade before the jump, at the arriving segment's ratio), where a badly matched jump
shows and the attack jumped to does not. `dj_audit::seams::SeamTaps` keeps the mix around
every jump while the audit renders; `audit` and `score_transition` fill `seam_rises_db` for
the jumps of the two clips inside the transition's span.

### Measured (EN-01, a 124 BPM fixture with drums, bass and chords)

- 16 passes of a 4-beat loop: worst S17 −2.5 dB natively and −3.5 dB stretched by 4 % (gate
  6 dB). The beat after the last pass lands 0.000 ms from where an unlooped clip plays it
  natively (the samples after the loop are identical), and within 0.9 ms over the four beats
  after it stretched (bounds 1 and 3 ms).
- A roll of 4, 2, 1 and ½ beat (14 jumps): worst S17 −2.5 dB natively, −2.6 dB stretched.
- A sine whose loop does not hold a whole number of cycles (every wrap jumps phase): largest
  step between samples 1.0 to 1.2 times the sine's own (a jump without the crossfade: 28
  times); no stretcher re-seek in 39 jumps.
- Two decks looping hundreds of times with every effect: offline twice and live give
  identical samples; no allocation; render speed above 20 times real time (the allocation and
  speed tests in `crates/dj-engine/tests/loops.rs`). `dj bench engine` now loops on all four
  decks in every round.

## Not decided here yet

- **Stem-source clips; a song on two decks; a song twice in a set (EN-02).** Whether a split
  song may be stretched rests on a residual EN-02 measures; the rule goes here.
- **Effects (EN-03):** the reverb bus, echo hold, varispeed (brake and spin-back, outside the
  stretcher's 0.5 to 2 range, amending ADR 0013 again) and the riser.

## Consequences

- The planner can write loop-outs, rolls, loop-ins and teases as one clip (TX-08, TX-09).
- Readers of a warp map that assumed a monotone source must allow jumps: the audit's
  `output_of` gives the first time a position plays; the inspector's warp curve shows a jump
  as a vertical step. The planner's own clip builder still writes no jumps.
- A loop's crossfade costs a second source read for 8 ms per jump; nothing else changes on
  the render thread.
- How a loop sounds (the crossfade on held notes, vocals cut by a wrap) needs ears: on the
  listening checklist.
