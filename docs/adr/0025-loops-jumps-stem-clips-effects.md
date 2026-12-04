# ADR 0025: Loops and jumps inside a clip; stem-source clips, varispeed and effects

Status: Accepted (2026-12-03) for loops and jumps (EN-01), effects (EN-03), and stem-source
clips, a song on two decks and a song twice in a set (EN-02). Amends ADR 0010 (the timeline
format), ADR 0013 (the stretch path) and ADR 0015 (the live session); EN-02 builds on ADR
0047 (stems played as windows) and amends ADR 0027 (transition records).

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

## Decision: effects (EN-03)

Four effects, each small, written here, and safe on the render thread: everything is
allocated when the engine is made or the timeline prepared, and the render thread allocates,
locks and logs nothing (the allocation tests cover each). Every lane is optional and skipped
when absent, so a timeline without them renders exactly as before (the echo's arithmetic is
unchanged when it is not held; `timeline-blend.json` and the golden files of the planner are
unchanged). The planner writes none of them yet; TX-09 (big moments) will.

1. **Reverb bus.** One reverb on the master bus (`dj_dsp::Reverb`): a feedback delay network
   of eight lines (30 to 72 ms) with an orthonormal Hadamard matrix, two Schroeder all-pass
   diffusers per channel in front, a high-pass on what is sent (`engine.reverb.highpass_hz`,
   200 Hz, so the bass stays dry) and a one-pole damping low-pass in each line
   (`damping_hz`, 6 kHz, unity at DC). Each line's gain gives a fall of 60 dB in
   `engine.reverb.decay_s` (2 s) at low and middle frequencies; the matrix is orthogonal and
   every gain under one, so the tail cannot grow. What is sent is scaled by √(1 − g²) per line,
   so a sustained signal sent at full level comes back near its own level at any decay. Lane:
   `reverb_send` per deck (0 to 1), taken after the fader and the echo (an echo can wash into
   the reverb); the decay is a setting, not a lane. When nothing is sent and the tail has been
   under −120 dBFS for twice the longest line, the reverb sleeps and costs a scan of the sends.
   The return is added to the master bus before the master gain.
2. **Echo hold.** Lanes `echo_hold` (0 to 1) and `echo_return` (0 to 1, unity when absent),
   both needing `echo_delay_samples`. Held, the echo's input closes, the tail filters leave
   the loop, the delay is read at a whole number of samples (interpolation would dull the loop
   a little on every pass) and the feedback rises to unity: the line repeats unchanged. A
   peak limiter inside the loop (instant attack, 50 ms release, ceiling
   `engine.echo.hold_ceiling_dbfs`, 0 dBFS) keeps it from ever passing its ceiling. The echo's
   output is added after the fader, so the fader cannot end a held loop: `echo_return` does
   (the end of a freeze on the downbeat of a drop). The feedback lane's own limit stays 0.99.
3. **Varispeed** (amends ADR 0013 again). A `varispeed` lane on a clip gives, from its first
   point to the clip's end, the rate at which the deck reads its source (source frames per
   output sample, −4 to 4): 0 is a stopped platter, negative reads backwards. From that point
   the warp map no longer moves the position; the warp map's last anchor still ends the clip.
   - The stretcher is crossfaded out (over `engine.stretch.bypass_crossfade_ms`) under the
     direct read and disengaged; a pitch shift ends with it. The read is the same cubic
     interpolation as the bypass path; faster than native speed it averages up to four reads
     spread over the frames passed (a box filter against aliasing on a spin-back).
   - The level follows the rate below `engine.varispeed.fade_below_rate` (0.25), as a
     record's does, so a brake ends in silence and never on a held sample.
   - The rate is not smoothed: its running sum is the position, which must be the same however
     a render reached it. `prepare` sums it once, off the real-time thread, and keeps the
     position every 1,024 samples; a deck starting inside a tail (a seek, a restarted clip)
     resumes from the checkpoint before it in at most 1,024 steps and gets exactly the value
     a deck playing through has (tested: difference 0).
   - Validation: the lane's first point lies inside the clip's span, no jump comes at or after
     it, and the tail is at most `TimelineLimits::max_varispeed_ms` (30 s).
   - The first point should hold the pitch being heard: the ratio on a deck reading its
     source directly, 1 on a stretching deck (which keeps pitch). A stretched deck braking
     from its ratio instead hands over with a 3 % pitch step and, measured, a few periods of
     beating during the crossfade; braking from 1 is seamless.
   - Reading backwards through a loop retraces it: the read goes through the jump table in
     the played coordinate.
4. **Riser.** Master lanes `riser_level` (RMS, linear, 0 to 0.32, at most −10 dBFS) and
   `riser_hz` (band-pass centre; required with the level). White noise through a unity-peak
   band-pass of quality `engine.riser.q` (2), scaled by the band's share of the spectrum so
   the level lane is the riser's RMS at any centre (measured within 0.9 dB from 200 Hz to
   5 kHz). The noise is a hash (SplitMix64) of a fixed seed, the output sample and the
   channel, not a running generator, so every render of a timeline makes the same noise from
   wherever it starts. Added before the master gain. It is the only sound the engine makes
   that is not in a song: `render_range` with chosen clips (an audit's solo and pair renders)
   leaves it out, so the scorecard measures the songs; TX-09 measures the riser against the
   mix (never louder than 12 dB under it) separately.

What the planner will use each for is in the lanes' doc comments (`DeckLanes`,
`MasterLanes`). Not built: a filter on a held echo (TX-09 filters what goes into the hold, or
asks for a filter on the echo's return), a reverb decay that moves (a lane), pre-delay.

### Measured (EN-03)

See `docs/acceptance/m10.md` under EN-03 for the numbers: the reverb's decay within 3 % of
the set value in the 500 Hz octave, a held bar repeating within 0.001 dB over 8 passes, a
brake falling in pitch without a rise from native and stretched decks, a spin-back reading at
exactly its rate, and live renders equal to offline ones with every effect.

## Decision: stem-source clips, a song on two decks, a song twice (EN-02)

1. **A clip may name the stems it plays.** `Clip::sources` lists stems (`drums`, `bass`,
   `vocals`, `other`); absent, the clip plays the whole track as before, so every timeline
   written before means what it meant (`timeline-blend.json` and `timeline-loop.json` are
   unchanged; `timeline-acapella.json` shows song A's vocal echoed out on deck 2 over its own
   instrumental on deck 3). Validation: not empty, no stem twice. The format stays version 1:
   the field is optional and skipped when absent.
2. **The deck plays only what the clip names.** Each stem's gain is its lane times 1 or 0;
   the stem lanes still shape the stems the clip names, and every effect of the deck (echo,
   reverb send, filters, the stretcher) acts on what it plays only. So the vocal can have its
   own echo while its instrumental stays dry on another deck: rendered, the instrumental deck
   equals the instrumental played as a track of its own (−316 dB), the vocal deck equals the
   vocal echoed as a track of its own (−330 dB), and before the echo opens the two decks are
   the song (−143 dB).
3. **Stems over the whole clip (ADR 0047).** A clip that names its stems and leaves some out
   needs them wherever it plays: `stem_windows` gives its whole played span (mapped through
   the warp map, 2 s each side), merged with the windows its stem lanes ask for, counted
   against `engine.memory.stems_mb` and loaded by the ready-by time like any window. Naming all
   four is the whole track and needs no stems.
4. **Without its stems, a split song plays once.** Where the stems are not loaded (given up
   with `stems_gone`, never stored, or a window late), a clip that names the drums plays the
   mix and one that does not plays nothing: an acapella and its instrumental then sound as the
   song, once (measured: the acapella's peak 0, the pair against the song −329 dB), and a tease
   without its vocal falls back to the tease with it. Audio first: never the song twice, never
   the beat gone. The planner's `stems_gone` replan (ADR 0047) then writes the stemless form.
5. **The same track on two decks at once** (warp spans overlapping in output time, different
   decks) is valid only when the clips name disjoint stems or play disjoint spans of the track
   (`SameTrackTwice` otherwise). On one deck the deck rule decides, as before.
6. **A split song plays at its own tempo and pitch.** Measured on `pop_hook_first_118` with its
   exact stems (`crates/dj-audit/tests/stem_clips.rs`), its vocal on one deck and the rest on
   another, both stretched by the same amount, against the song stretched whole on one deck:
   residual +3.1 dB at ratio 1.02 and +2.4 dB at 1.04 (worst second +5.3 dB); at ratio 1 the
   two decks are the song (−143 dB), and the whole song on another deck against the first is
   −328 dB, so the difference is the stretcher fed two parts, not the decks. The gate was
   −30 dB: each part through its own phase-locked stretcher takes its own phases, and the two
   do not add up to the song. **Rule:** two clips of one track that name disjoint stems over
   overlapping spans of it must both be native (every warp segment at ratio 1 within
   `NATIVE_RATIO_TOLERANCE`, the engine's own bound, and no pitch lane away from 0), so neither
   engages a stretcher; `SplitStretched` otherwise. The other song does the stretching (the
   mashup passage, TX-07). A clip of named stems that plays alone (a vocal over another song,
   its instrumental not playing) may be stretched.
7. **A song twice in a set.** The play order's rule stays (a track may come back after half
   the pool it was chosen from, PF-03). The compiled timeline's first clips are the play
   order's, one per track (clip `k` plays `order[k]`). A transition may add clips of its two
   songs after them (`Compiled::add_clip`), each with a role (`ClipRole`: `tease`, `acapella`,
   `loop`; its own two clips are `outgoing` and `incoming`): a tease is of the incoming song
   and ends before its real entry; the others are of either song. Any other clip of a track is
   a repeat, and `Session::check` (the randomized test, the soak) refuses it through
   `Compiled::check_clips`. The added clips' gain staging (EN-04) is the caller's.
8. **A transition record holds its clips with their roles.** `TransitionRecord::timeline`
   holds outgoing, incoming, then any added clip; `roles` names each. It is left out when the
   transition is its two clips, so records of ordinary transitions are as before, and records
   written before EN-02 load with `TransitionRecord::roles()` giving outgoing, incoming.

### What EN-02 leaves to others

- Writing teases, acapellas and mashup passages (TX-07, TX-08): the planner compiles none yet,
  so what is played is unchanged (`PLANNER_VERSION` stays).
- The audit's `score_transition` finds a transition's clips by track: a tease of the incoming
  song is a second clip of it, which TX-08 must give the scorecard by role.

## Consequences

- The planner can write loop-outs, rolls, loop-ins and teases as one clip (TX-08, TX-09), and
  teases, acapellas and mashup passages as clips of named stems on decks of their own (TX-07,
  TX-08), a split song at its own tempo.
- Readers of a warp map that assumed a monotone source must allow jumps: the audit's
  `output_of` gives the first time a position plays; the inspector's warp curve shows a jump
  as a vertical step. The planner's own clip builder still writes no jumps.
- A loop's crossfade costs a second source read for 8 ms per jump; nothing else changes on
  the render thread.
- The planner can write echo freezes, reverb washes, brakes, spin-backs and risers (TX-09).
  Each effect's cost is bounded and paid only where its lane is present, the reverb's only
  while it rings.
- How a loop sounds (the crossfade on held notes, vocals cut by a wrap) needs ears: on the
  listening checklist.
