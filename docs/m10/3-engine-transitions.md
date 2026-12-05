# M10 tickets 3: the engine's vocabulary, and transitions worth hearing

Read `plan.md` first. This file holds the design of how the DJ decides, then the EN tickets
(what the engine can play) and the TX tickets (what the planner chooses). File references are
to commit e866fb9.

## 1. How the DJ decides

Sections 3 and 4 of `docs/transitions/plan.md` still describe the order a DJ thinks in and the
scorecard. M8 built the first half: a mix map, a predictor, level kept steady. What follows is
the second half.

### 1.1 A technique is a family with parameters

Today a transition is one of seven templates with fixed shapes. From TX-02 a transition is:

- a **family** (what kind of move it is), from the table in 1.2;
- **parameters** chosen for this pair, inside ranges set in `dj_core::config`: stage lengths in
  beats, which band or stem moves when, echo delay in beats and feedback, filter start, end
  and resonance, loop lengths, pitch shift for each song, how many bars a tease plays and how
  long before the real entry;
- **clips**: not always two. A tease is a third clip of the incoming song; an acapella is a
  clip that plays one stem; a loop is a clip that jumps;
- **declarations**: whether it contains a build, and whether it contains a moment (a drop, a
  cut, a reset) and at which output time. The scorecard reads them (S2, S4, S16);
- a **stemless form**, or a statement that it needs stems, in which case it is never chosen
  without them.

Every family states its musical intent in its doc comment (AGENTS.md).

### 1.2 The vocabulary

"Gap" means it works across a tempo or key difference too large to blend. Today only echo-out
and cut do, which is why three transitions in four are one of those.

| Family | What happens | Needs | Gap | Ticket |
|---|---|---|---|---|
| Bass-swap blend | Beat-matched overlap on a phrase; the bass changes hands on a downbeat | tempo, key | no | exists; TX-02 varies length and swap point |
| Quick blend | The same over 8 to 16 beats | tempo, key | no | exists |
| Tempo ride | Tempo moves gradually around a blend | gap inside the ramp limit | small | exists as tempo-ramp blend |
| Filter fade | One song is swept out by a filter while the other rises | a beatless or sparse passage on one side | some | exists; TX-02 adds resonance and shape |
| Half and double time | A blend at 2:1 | 70 with 140, 85 with 170 | folded | TX-06 (stemless form allowed) |
| Vocal-safe blend | A blend where the incoming drums come first and its vocal waits until the outgoing vocal has left | vocal activity | no | TX-06 |
| Part swap | Over 16 to 32 beats the songs trade parts: drums, then bass on a phrase, then music, then vocal | stems | no | TX-06 |
| Drums bridge | Only the drums of one song under the other; drums have no key, so keys need not match | stems, tempo | key | TX-06 |
| Acapella bridge | The outgoing vocal keeps singing over the incoming instrumental, or the incoming vocal arrives over the outgoing instrumental | stems; the notes fit (1.5) | no | TX-06, TX-07 |
| Mashup passage | 16 to 64 bars of one song's vocal over the other's instrumental, chosen from the mashup map | stems; the map | no | TX-07 |
| Echo-out | The last phrase (with stems, only its vocal) feeds a tempo-synced echo; the next song lands on its one | nothing | yes | exists; TX-02 varies it, TX-06 adds the vocal-only form |
| Echo hold into a drop | The outgoing phrase is frozen in the echo for one or two bars, filtered, and the next song drops | a strong entry | yes | TX-09 |
| Reverb wash | The outgoing song dissolves into a reverb tail for 2 to 4 beats; the next enters on the one | a strong entry | yes | TX-09 |
| Cut on the one | A cut on a downbeat from the end of a phrase onto a hook, a drop or a first beat | trusted downbeats; a strong entry | yes | exists; TX-05 gives it better entries |
| Roll into a drop | The outgoing song's last bar loops at 4, 2, 1 and half a beat under a rising filter, optionally a beat of silence, then the next song lands | loops; a strong entry | yes | TX-09 |
| Drop swap | The outgoing song's build plays; where its own drop would land, the incoming song's drop lands instead | a build in one, a drop in the other | usually | TX-09 |
| Double drop | Both drops together for 8 to 16 bars with one bass, then one leaves | two drops; tempo within 3 %; notes fit | no | TX-09 |
| Reset | A brake or a spin-back clears the floor before a song at a very different tempo or mood | varispeed | yes | TX-09 |
| Tease and recall | 4 to 8 bars of the incoming song's hook play under the outgoing song, go away, and the song arrives for real 16 to 32 bars later, on that hook | loops or a second clip; hooks | no | TX-08 |
| Loop-in | A bar of the incoming song's beat loops under the outgoing song to make the intro it never had | loops; drums at the entry | no | TX-08 |
| Plain crossfade | A short fade | nothing | yes | exists; last resort |

### 1.3 Choosing: enumerate, gate, predict, audition, repair, score

For the next transition, in this order:

1. **Enumerate** families × parameter choices × exits × entries. Parameter choices are a small
   fixed grid per family (for example three lengths and two swap points), not a search.
2. **Gate.** Drop candidates whose preconditions fail (no stems, no drop, downbeats not
   trusted, tempo outside the family's limit, stem window cannot be ready).
3. **Predict** the scorecard for the rest from stored features: level, each band, bass, vocal
   and tonal overlap (TX-01 completes the predictor). Drop predicted gate failures when
   something else survives.
4. **Score:** cost = risk + misfit − wow + repetition.
   - *Risk:* how close the predicted numbers are to their gates.
   - *Misfit:* how far the pair is from what the family wants (off a phrase, mid vocal line,
     keys unsure, a long stretch).
   - *Wow:* a value per family, scaled by the style value and by how well its preconditions
     are met. A plain crossfade has none; a mashup passage on a strong pair has the most.
   - *Repetition:* a penalty when the family was used in the last few transitions, larger the
     more recent; the same variant twice in a row is refused when anything else is within a
     margin; moments are refused when the budget for the style is spent (V4).
5. **Audition** the best few (TX-04): render each through the offline engine, measure it with
   the audit's own meters, and **repair** what the meters flag with a bounded set of changes.
   The measured numbers replace the predicted ones.
6. **Choose.** Among candidates within a small margin of the best, the choice is made by a
   number derived from the set's seed and the transition's index, so a set is varied and still
   the same every time for the same inputs.

History (which families were used, how many moments) is an input to the planner, recorded with
each transition as part of the situation it saw (ADR 0027), so replaying a record re-creates
the decision.

### 1.4 Audition, and the planner's purity

The architecture rule is that the planner never touches audio and is deterministic. Audition
keeps both: it lives outside `dj-planner`, takes candidate timelines, and returns scorecards.
The planner is then called again with those numbers as inputs. The offline engine is
deterministic, so the scorecards are a function of the files and the candidates; a test
renders one candidate twice and compares the bits.

Audition has a time budget (PF-01's table). Over budget, short of memory (PF-07), or with a
song that cannot be decoded in time, the planner uses its prediction, and the record says
which it was. A skip auditions at most two candidates against a 2 s deadline.

Repairs are a fixed list, at most two rounds per candidate:

| The meters say | Repair |
|---|---|
| Hole (S1) | Hold the outgoing song longer, or enter one phrase later where the incoming song is louder |
| Jump (S2) | Lengthen the rise, or trim the incoming song's gain |
| Bass clash (S5) | Move the bass handover earlier; keep the incoming low band out until it |
| Vocal clash (S6) | Shift the entry by a phrase; with stems, keep the incoming vocal out until the outgoing one has left |
| Vocal cut (S11) | Move the exit to the end of the line, or echo the vocal out |
| Beat offset (S7) | Nudge the incoming anchor by the measured offset if it is under 25 ms; else fall to an unsynced family |
| Key clash (S9) | Shift the incoming song by one or two semitones; else shorten the tonal overlap or use a drums bridge |

### 1.5 Whether two songs' parts fit: the mashup map

For every ordered pair (V gives the vocal, I the instrumental) where both have stems:

1. **Tempo.** Ratio within 8 %, preferring 5 %; 2:1 and 1:2 count after folding. The vocal is
   never stretched more than S12 allows.
2. **Notes.** Compare V's vocal pitch-class profile per beat with I's bass-plus-other profile
   per beat (AN-05), over every candidate alignment of a sung section of V with a section of
   I on phrase boundaries, and over shifts of I by −2 to +2 semitones. The score is the mean
   similarity over the passage. The instrumental is what gets shifted; the vocal keeps its
   key.
3. **Shape.** V's section is mostly sung; I's section is at body level; I's own vocal is
   muted by its stem, and passages where I has no vocal anyway are preferred (less bleed).
4. Keep the best three partners per song with the passage (bars in each song), the shift and
   the stretch.

The map is computed in the background (PF-07), stored in the library and versioned. It is not
symmetric: V over I says nothing about I over V. A mashup passage is still auditioned, and is
dropped if two vocals overlap for more than 2 s (bleed in a stem counts) or S9 fails.

### 1.6 Choosing songs: waves, links, style

- **Waves.** Energy moves in waves of three to five songs: rise, peak, release. The fixed arc
  in the configuration becomes a wave generator whose height and length follow the style
  value.
- **A candidate is scored by the best transition actually available to it** from the current
  song's upcoming exits (by prediction), not by tempo and key alone. Routes through half and
  double time, and through a pitch shift, count.
- **Links** make a choice clever: a shared title word, a sung line that names the next song
  (if AN-07 was built), the same artist twice as a deliberate double, a run from one era, a
  step up of one or two semitones as a lift, a deliberate contrast after three similar songs.
  A link is a small bonus among candidates that are already clean. **Clever never beats
  clean:** no link may pick a transition that fails a gate or is worse than the best by more
  than the link bonus.
- **Style**, one number from 0 (regular) to 1 (funky), sets how much of a song plays, which
  families are allowed and how often, the moment budget, and how far tempo and pitch may be
  pushed (TR-13).

## 2. Engine tickets

Real-time rules apply to everything here: no allocation, locks, system calls or logging on the
render thread; every buffer is made when the engine is made; the allocation tests and the
render-speed bound (at least 20 times real time) cover each new path.

#### EN-01 · Loops and jumps inside a clip (ADR 0025) · L

**Why.** A warp map's anchors must strictly increase in both output and source
(`crates/dj-core/src/timeline.rs:679`), so a clip cannot loop or jump. Chaining clips of the
same track resets the stretcher, the filters and the echo (`crates/dj-engine/src/deck.rs`,
where a new clip starts), which clicks. So there is no loop-out, no roll, no loop-in.

**Do.**
- **Write ADR 0025** (reserved since M8, never written). Decide between the two options TR-12
  named. The recommendation: a warp map may contain **jump anchors**. Output time still
  strictly increases; source position may move anywhere at an anchor marked as a jump. A loop
  is a jump back; a roll is shorter and shorter loops. The planner knows every jump in
  advance, so live and offline renders stay identical.
- **In the deck:** at a jump, read the old and the new source positions together for a short
  equal-power crossfade (5 to 10 ms, a setting) and feed the stretcher that one continuous
  signal, so the stretcher, filters and echo never reset. Jumps are expected on beats; the
  crossfade handles the rest.
- **Validation:** the timeline check accepts jumps only at marked anchors, keeps every other
  rule (ratio limits, deck ownership), and bounds how many jumps a clip may hold.
- The schema, the example timeline and the audit's renderer follow; S17 (GW-03) measures
  seams.

**Done when.** A looped fixture, 16 passes of 4 beats, with and without stretching: S17 holds
at every seam; the beat after the last pass is within 1 ms of where an unlooped clip would
put it without stretching and within 3 ms with it. A roll of 4, 2, 1 and half a beat renders
without a seam failure. Offline and live renders of the same timeline are identical.
Allocation tests pass.

**Touches.** `crates/dj-core/src/timeline.rs`; `crates/dj-engine/src/deck.rs`; `schemas/`.

#### EN-02 · Stem-source clips; a song on two decks; a song twice in a set · L

**Do.**
- **A clip may name the stems it plays.** Default: all, as today. A clip of only the vocal on
  one deck and a clip of the rest on another lets each have its own effects and its own
  timing (echo only the vocal; a hook teased without its vocal).
- **The same track on two decks at once** is allowed by the validator when the clips name
  disjoint stems or do not overlap in the source.
- **Measure before allowing a stretch.** Render a fixture as vocal on one deck and the rest on
  another, both stretched by the same amount, and compare with the same song stretched whole.
  If the residual is above −30 dB, a split song must play at its own tempo (the other song
  does the stretching); record the number and the rule in ADR 0025.
- **A song twice in a set.** `Session::check` refuses repeats
  (`crates/dj-server/src/session.rs:1458`). Allow a declared tease: clips of a track that
  belong to a transition into that same track, ending before its real entry. Nothing else may
  repeat. Update the session invariants, the randomized test and the soak.
- A transition record holds two clips today (`crates/dj-server/src/record.rs`): make it hold
  the clips the transition has, with roles (outgoing, incoming, tease, acapella, loop), and
  keep old records loadable.

**Done when.** Tests: an acapella on one deck with echo while its instrumental plays dry on
another; a tease of a track followed later by that track; the measured residual and the rule
written down. Live-session invariants hold in the randomized test.

#### EN-03 · Effects: reverb, echo hold, brake and spin-back, riser · L

Each is small, ours, and safe on the render thread. Each gets lanes, validation, schema
entries, and a unit test on a synthetic signal that shows what it does.

**Do.**
- **Reverb.** One reverb on a bus that every deck can send to (a feedback delay network of
  fixed size, made with the engine). Lanes: a send per deck; decay as a setting. Test: an
  impulse gives a tail of the set decay, within 10 %, with no growth.
- **Echo hold.** The echo's feedback is limited to 0.99 today. Add a hold: input closed,
  the loop kept at unity with a gentle limiter inside it so it cannot grow. Test: a held bar
  repeats for 8 passes within 1 dB and never exceeds its first pass.
- **Varispeed.** For a clip's tail only: the stretcher is crossfaded out and the source is
  read by an interpolating resampler at a rate given by a lane, which may fall to zero (a
  brake) or go negative (a spin-back). Outside the stretcher's 0.5 to 2 range by design
  (ADR 0013 is amended). Test: a brake over one beat ends in silence with pitch falling
  monotonically; a spin-back reads the source backwards.
- **Riser.** A noise source through a band-pass whose centre rises, on the master bus before
  the limiter. Lanes: level and frequency. The noise comes from a fixed-seed generator so a
  render is repeatable. It is the only sound the engine makes that is not in a song; TX-09
  uses it sparingly and it is on the listening checklist.
- **Planner-facing:** each effect has a doc comment saying what a DJ uses it for.

**Done when.** The tests above; allocation tests; `dj bench engine --check` with every effect
on four decks; render speed above 20 times real time.

#### EN-04 · The lanes nobody writes; headroom for four decks · M

**Do.**
- Make the planner able to write what the engine already has: mid and high EQ, filter
  resonance, the echo on the incoming deck as well as the outgoing one, a pitch lane that
  moves, and the master gain. Compile-level helpers and tests only; TX-02 and later decide
  when to use them.
- **Headroom.** With three or four decks sounding (a tease, a double drop), measure how hard
  the master limiter works on the fixture sets. Add to the audit: the longest time the limiter
  reduces gain by more than 3 dB. Compile-time gain staging keeps it under one second, using
  the predicted level.
- The engine defaults to four decks; confirm in `dj bench engine` that four stretching decks
  with stems hold the block budget.

**Done when.** A test per lane shows the planner's value reaching the engine's parameter. The
limiter measure is in the audit and holds on a four-deck fixture timeline.

## 3. Transition tickets

Every TX ticket reports in `docs/acceptance/m10.md`: fixture gates, the real-set aggregate
before and after (per-transition gates, V1 to V8, technique counts), S15, and the feedback
benchmark when a log is available. Each bumps `PLANNER_VERSION` when what is played changes.

#### TX-01 · The remaining rough edges · L

**Why.** 86 of 94 on the real set against a target of 95 %. The causes are known in kind:
bass clashes nobody predicts, a stretch limit that contradicts its gate, the last holes, and
keys priced crudely.

**Do.**
- **Complete the predictor.** Model EQ and filters per band (AN-01), and from that predict S5
  from the stored per-beat bass levels through each family's low-band automation. Add
  predicted S5 to the cost, and make a predicted clash of over one beat infeasible when
  anything else survives.
- **One stretch limit.** The planner may ramp tempo by 10 %; S12 allows 8 % on an audible
  vocal. Cap at 8 % whenever a vocal is audible or unknown; allow up to 10 % only where vocal
  activity is known to be absent for the stretched span.
- **The last holes, the jump, the beat offsets.** Take every failing transition from the
  GW-04 baseline, find why the prediction missed or why the planner had no better option
  (the cause table), and fix causes, not cases.
- **Off-phrase exits and key clashes** from the M8 record (21 and 9 of 318): the same
  treatment. Price an unsure key by the confidence the analysis already reports instead of a
  flat prior (AN-05 later makes that confidence better), and when keys are unsure prefer
  families whose tonal overlap is under 2 s.
- **Level steps between songs** (backlog: a quiet master capped at +12 dB still sits about
  10 LU under its neighbour): add the body-level difference after normalisation to selection
  and gate it as V6.
- Work the worst ten by score, as TR-19 describes, until two rounds find nothing new.

**Done when.** Every per-transition gate passes on the fixture sets. On the real set at least
95 % of transitions meet every gate over seeds 1 to 5, or the number reached is recorded with
each remaining failure's cause. S15 still holds, now including S5.

#### TX-02 · Techniques with parameters · L

**Do.**
- Implement section 1.1: `TransitionSpec` (`crates/dj-core/src/transition.rs`) gains the
  family, the parameters, the clip roles and the declarations. The seven templates become
  families with parameter grids. `TemplateCosts`, a fixed list of seven
  (`crates/dj-core/src/config/planner.rs`), becomes a table keyed by family, each entry with
  its base cost, wow value, limits and parameter ranges, every one documented with a default
  (AGENTS.md: thresholds live in `dj_core::config`).
- **Parameters that vary today's families:** overlap of 8, 16, 32 or 64 beats (and 4-bar
  points for the short ones, AN-01); the bass handover at the first, middle or last phrase
  boundary; echo delay of a half, three-quarter or one beat with feedback to match and a tail
  of one to two bars; filter fades with a resonance and a choice of which song is swept; a
  cut preceded or not by a one-beat gap.
- **Declarations for every family** replace the audit's special case
  (`declares_drop: t.template == TemplateKind::CutOnOne`, `crates/dj-audit/src/run.rs:562`).
- The predictor, the compiler, the records, the replay, the schemas and the UI types follow.
  Records written before this must still load and replay: keep the old names as aliases.
- Parameter choice at this stage is by predicted cost alone; variety comes in TX-03.

**Done when.** Each family has a test per parameter showing the parameter reaching the
timeline. Replaying the committed feedback sample works. The fixture gates pass. The example
timeline and schemas change deliberately, with the reason in the commit. ADR 0033.

#### TX-03 · Variety and pacing · M

**Do.**
- Implement the repetition and moment-budget terms of section 1.3, with their settings in
  `dj_core::config` (window of 4 transitions; penalty by recency; the same variant twice in a
  row refused when another candidate is within the margin; moment budgets by style as in V4;
  until TX-10 the style is fixed at 0.5).
- The seeded choice among near-equal candidates (1.3, step 6).
- History joins the planner's state and each record's situation.
- Turn on V1 to V4 as gates in the fixture acceptance test.
- Use the cause table (GW-03): if blends lose mostly to "key unsure" or "tempo gap", say so
  in the record. Variety that the current families cannot supply across a gap arrives with
  TX-06 and TX-09; do not force a blend that fails a gate to satisfy V1.

**Done when.** On the fixture sets at three seeds: V2 holds, V1 ≤ 40 % and V3 ≥ 5 wherever the
set's pairs allow it (where they do not, the test states the reason from the cause table
rather than failing). The per-transition pass rate is not lower than after TX-02. The planner
is still deterministic: same folder, seed and history, same set (property test).

#### TX-04 · Audition: render, check, repair · L

**Do.**
- Implement section 1.4. A new module beside the audit (`dj-audit`, or its own crate if the
  dependency graph asks for it) with one entry: candidates in, scorecards and repaired
  candidates out. It decodes windows (PF-04), renders through the offline engine and scores
  with the audit's metric functions, the same ones the acceptance gates use.
- **One render per candidate if the budget needs it.** The audit renders each song alone and
  then the mix (three passes). If four candidates do not fit the budget, have the offline
  renderer also write each deck's post-fader signal in the one pass.
- The repair table of 1.4, each repair a pure change to the candidate, re-auditioned.
- **In the live process:** audition runs under the scheduler (PF-07), off the control loop.
  The plan is made from prediction at once, as today, and upgraded when audition returns,
  never later than the commit point of the transition (ADR 0015). A skip uses the short form.
- **The measurer reuses it.** When the transition that played is the candidate that was
  auditioned, its record takes the auditioned numbers instead of rendering again (the
  measurer costs about 8 CPU-seconds a transition today).
- The record says "auditioned" or "predicted" and carries both sets of numbers. S15 is now
  also reported as prediction against audition.
- `dj audit` and `render --auto` use audition too, so offline sets match live ones.

**Done when.** A candidate rendered twice gives identical bits and scorecards. On the fixture
sets, every transition that played was auditioned, and none that fails a per-transition gate
was chosen while a passing candidate existed. Budget met in `dj bench` (four candidates in
6 CPU-seconds on the dev Mac). A 12-hour soak with audition on is clean. On the real set the
pass rate is not lower than after TX-01, and the count of repaired transitions is recorded.
ADR 0034.

#### TX-05 · Leave and enter like a DJ · L

**Do.**
- **Exits** use the events: after a hook; where a vocal line has just ended; before a
  breakdown; at the end of a drop's phrase. Never inside a vocal line unless the family
  echoes the vocal out. The rule "exits from the second half" (`exit_from_fraction`) becomes
  a minimum play time and a number of hooks heard, both set by the style.
- **Entries** use them too: an intro with a beat; the top of a verse; straight onto the hook
  or the drop for a cut or a moment. An entry later than the first 40 % of a song
  (`entry_until_fraction`) is allowed when it is a hook or a drop and enough of the song
  remains to play.
- Read the fields surfaced in AN-01 (drums before and after, pitched after, intro kind,
  ending kind) in the misfit term.
- Half-phrase points for the short families.
- Without vocal data or hooks, behaviour falls back to today's, and tests cover that path.

**Done when.** On fixtures: S10 and S11 hold; a test per rule (an exit lands after the
labelled hook; no exit inside a labelled vocal line; a cut enters on the labelled drop). On
the real set with stems: S11 passes on at least 95 % of transitions, and the share of exits
that follow a hook is reported.

#### TX-06 · Techniques that use the stems · L

**Do.** Implement, as families with stemless forms where the table in 1.2 allows: the
vocal-safe blend, the part swap, the drums bridge, the acapella bridge (both directions, on
one deck with stem lanes where no separate effect is needed), half and double time, and the
vocal-only echo-out (EN-02 when the vocal needs its own deck). Each states its intent, its
preconditions and what it does bar by bar.

**Done when.** A fixture test per family shows its intent on the fixtures' exact stems (for
example: during an acapella bridge exactly one vocal is active and the other song's drums
carry the beat; during a drums bridge no pitched part of the bridging song is audible). S6
holds on every stems-aware transition. With stems withheld, each falls back and the gates
still pass. V7 is reported on the real set in the personal build.

#### TX-07 · Mashups: the map and the passage · L

**Do.**
- The mashup map of section 1.5: a background job, a library table, a version. For 107 songs
  it is about 11,000 ordered pairs of small comparisons; bound the work per pair and measure.
- The mashup passage family: 16 to 64 bars, on stem-source clips (EN-02), with the
  instrumental shifted by up to two semitones and the stretch on the instrumental where the
  rule of EN-02 requires the vocal's song to keep its tempo.
- Selection (TX-10) is told which candidates are mashup partners of the current song; a
  partner earns the family's wow value only when the map's score clears a threshold.
- Audition rejects a passage with over 2 s of double vocal or a failed S9; the next-best form
  (an acapella bridge, then a blend) is tried.

**Done when.** On fixtures built to fit (two fixtures in compatible keys, one with a vocal):
the map ranks the fitting pair first and finds the right shift when one fixture is rendered
a semitone away; a pair in clashing keys is not offered. A mashup passage on fixture stems
passes every gate, with exactly one vocal audible. On the real set in the personal build:
how many songs have a partner, how many passages were played per set, and V8, as aggregates.
The passage is on the listening checklist. ADR 0035.

#### TX-08 · Tease and recall; loop-in · L

**Do.**
- **Tease and recall.** When the incoming song has a hook and the pair is beat-matchable:
  4 to 8 bars of its hook (the strongest bars, AN-04; without its vocal when stems allow and
  the outgoing vocal is singing) play under the outgoing song 16 to 32 bars before the real
  transition, then leave. The real transition enters the song on that hook or leads to it
  within a phrase. The tease is part of the transition's record and is auditioned with it.
- **Loop-in.** For a song whose entry has drums but no usable intro: one bar of its beat
  loops (EN-01) under the outgoing song for 4 to 8 bars, then releases into the song.
- Both count against repetition as their own families and against the moment budget as half
  a moment.

**Done when.** Fixture tests: the teased bars are the labelled hook; the real entry follows
within the stated distance; the session invariants hold with a track appearing twice. A
loop-in on `pop_hook_first_118`-like material holds S7 and S17. Gates pass.

#### TX-09 · Big moments · L

**Do.** Implement the moment families of 1.2: echo hold into a drop, reverb wash, roll into a
drop, drop swap, double drop, reset. For each:

- **Preconditions,** checked from the analysis (a build in one song and a drop in the other
  within a tempo the stretch allows; two drops with notes that fit; a strong entry: a hook, a
  drop, or a first beat at body level).
- **What it does, bar by bar,** in its doc comment, and its declarations (where the moment
  lands).
- **Restraint.** The riser is off below style 0.5 and never louder than 12 dB under the mix.
  A reset is at most one in ten transitions and only across a tempo gap over 15 % or at the
  bottom of a wave. A double drop needs both songs' downbeats trusted and keeps one bass.
- Each is the across-the-gap alternative to an echo-out, which is what makes sets less samey.

**Done when.** A fixture test per family on `edm_drop_128` and its neighbours shows the
intent (in a drop swap, the incoming drop lands on the bar where the outgoing drop was
labelled). S16 and S17 hold on every one; S2 within the moment allowance. On the real set,
V1, V3 and V4 are met at style 0.5 without stems, or the cause table says what the library
lacks. Each family is on the listening checklist.

#### TX-10 · Choosing the next song; the style value · L

**Do.**
- Implement section 1.6: waves in place of the fixed arc; a candidate scored by its best
  available transition; routes through half and double time and through pitch shift; energy
  from the sound character (AN-06) instead of the provisional number; stems readiness and
  mashup partners as inputs.
- **Style** (TR-13): one number, in configuration, in the status, set with `POST /v1/style`,
  saved with the session, recorded with each transition. It sets how long a song plays
  (V5's bands: write them here), which families are allowed and their wow values, the moment
  budget, and the tempo and pitch limits.
  **V5's bands** (set by TX-10, ADR 0036): the median share of a song played, from its
  arrival's pivot to its departure's, is at least 60 % below style 0.25, 45 to 75 % from 0.25
  to 0.75, at most 60 % from 0.75.
- Deterministic for a given library, seed, style and history.

**Done when.** Property tests (no repeats beyond declared teases, deterministic). On the real
set, audits at style 0, 0.5 and 1 over seeds 1 to 5 each meet the 95 % target, and V4, V5 and
the family mix move with the style as stated. ADR 0036.

#### TX-11 · Clever links · M

**Do.** The links of section 1.6, each a small, documented bonus under one cap
(`planner.links.max_bonus`): shared title word (AN-06); a believed sung line that contains
the next title's words, with the entry placed after that line where possible (AN-07, if
built); a deliberate double; an era run; a lift of one or two semitones; a contrast. The
record says which link was used and its words (five at most), so the show can say it.

**Done when.** Tests on fixtures with tagged titles: a linked candidate wins among equals and
never against a cleaner transition. On the real set: links per set by kind (V8), and the pass
rate is not lower than before the ticket.

#### TX-12 · Skip, finished · M

**Do.** What TR-14 left: a skip pressed during an echo-out's tail must not skip the song that
has just arrived (fix where the outgoing end is taken); confirm against the code that the
pending skip in the status, skips recorded as signals, and the soak with skips are all in
place (M9 built them), and add what is missing. A skip auditions its short list (TX-04) and
may use any family whose preconditions hold inside the 60 s window, including the moments.

**Done when.** A test presses skip in an echo tail and the arriving song stays. Skips at
random moments keep every invariant and pass the gates. The soak with skips is clean.

#### TX-13 · Review until nothing new is found; the listening pack · L

**Do.**
1. Fixture gates in CI; `scripts/eval-real` at style 0, 0.5 and 1, seeds 1 to 5, in the
   personal build and with default features.
2. For the worst ten transitions by score in each run: open the report, read the curves, find
   the cause, fix it in the planner or the analysis, run again. Repeat until no gate fails
   outside written exceptions and two rounds in a row find nothing new.
3. Audit sets with skips at random moments; soak with skips and audition; the audio check
   with the show open.
4. **The listening pack.** `target/listening/<date>/`: for each family that played, three
   clips (best, median and worst by score) with a page that names the family, what the
   software intended and its numbers, and a line to tick. It names songs, so it stays under
   `target/`. Add to `docs/listening-checklist.md`, under M10, what only ears can judge: drum
   punch through the splitter, vocal artefacts, whether a tease feels musical, whether a
   moment feels earned or cheap, the riser, the reverb tail, the brake.
5. Feedback benchmark before M10 and now, if a log is available.

**Done when.** Every gate in `plan.md` section 4 holds as stated or is listed under "Not met"
with its cause; the listening pack exists; the baseline against final numbers is in
`docs/acceptance/m10.md`.
