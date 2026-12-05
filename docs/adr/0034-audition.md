# ADR 0034: Audition: render, check, repair (amends 0014, 0022)

Status: Accepted (2026-12-03, M10 TX-04)

## Context

Until TX-04 a transition played as the planner predicted it would sound. The predictor (TR-09,
TX-01, TX-02) sees stored features only, and on the owner's music after TX-03 it let 23 of
480 transitions fail a gate (cut landings, entries below body, holes, timing misses).
Widening its margins did not help. The engine renders 20 to 55 times faster than real time,
so the software can listen before it plays (`docs/m10/plan.md` section 3, finding 2).

The planner never touches audio and is deterministic (ADR 0014). Audition must keep both.

## Decision

**Audition lives beside the audit** (`dj_audit::audition`), not in the planner. The planner
gains pure functions only (`dj_planner::audition`):

- `Planner::audition_candidates(state, chosen, k)`: the planner's pick by prediction first,
  then its next options into the same song (each family's cheapest and its cheapest of
  another variant), cheapest first after variety.
- `Planner::repairs(state, candidate, faults, tried)`: the repair table of
  `docs/m10/3-engine-transitions.md` 1.4, each repair **another of the planner's own options
  for the same pair**, the cheapest that makes the change the table asks for (a later entry,
  the same move longer or shorter, an earlier bass swap, an echo-out from the same exit, a
  later exit, an unsynced family from the same exit, another pitch shift, another family).
  Every option is enumerated without pruning for this (`templates::all_options`).
- `Planner::choose_auditioned(results)`: the first candidate that meets every gate; when
  none does, the fewest failed gates, then the best score, then the earliest.

The measurements come back as `Verdict`s (the faults, the score, the hole, jump and bass
clash): the planner is called again with them as inputs.

**Two repair forms of the table are not built**, because the transition has no parameter
for them and every other form is: "trim the incoming song's gain" (S2: the rise is lengthened
instead, or another family is taken) and "nudge the incoming anchor by the measured offset"
(S7: an unsynced family from the same exit is taken instead). Each would add a field to
`TransitionSpec` (records, schemas, the UI's types); they are left for the ticket that needs
them.

**One render per candidate.** The engine renders only the two songs' clips, only around the
transition: from what S2 and S3 read before it (the transition's span again, at least 8 s,
plus 1 s for the meters to settle) to what S2 and S4 read after it. It hands over each
deck's post-fader signal with the mix (`Engine::render_block_tapped`,
`dj_engine::render_range_tapped`), so the songs alone and the mix come from one pass. The mix
is summed from the decks' signals, so it may differ from a normal render in the last bit; it
is the same every time. The clips are compiled as the set plays them: with the transition
into the outgoing song (its entry, its pitch) and the candidate.

**Body levels** (what S1, S3, S4, S5 and S16 measure against) are, in the audit, percentiles
of each song rendered alone over its whole clip. An audition measures them from the song's
own audio over the span its clip plays (the outgoing song from its entry to the exit; the
incoming one from its entry to its end, since its exit is not planned yet), with the same
meter, moved by the clip's trim; each song once per auditioner. Against the whole-set audit
of the same sets the audition's hole and jump agree within 0.2 to 0.5 LU and 0.1 to 0.3 dB
at the 90th percentile on the fixture sets (TX-04's record). The body level is the 70th
percentile of short-term loudness or the integrated loudness, whichever is higher, as
analysis defines it (ADR 0023): without the integrated floor a played part that is mostly
breakdown and kick outro read 12 dB under its drops (TX-10's follow-up, the small-model S15
miss).

**Bounded by count, not time, where a set must be repeatable.** An audition renders the
candidates in order and stops at the first that passes; a candidate that fails is repaired
(at most `planner.audition.repair_rounds`, 2, rounds) before the next is tried; at most
`max_renders` (8) renders and `candidates` (4) candidates. `dj audit` and `dj render --auto`
audition every transition this way before the next is planned, so the same folder and seed
give the same set, byte for byte. The live process adds a time limit
(`budget_s`, 6 s, and never past the transition's commit point): past it, what was measured
so far decides, or the prediction plays; the result is a command in the command log, so a
replay gives the same set whatever the timing was.

The session keeps what each audition settled (the prediction's pick and what plays, the last
32): a replan that picks the same transition again plays what was auditioned instead of
asking again. A result is refused when the transition it settles is no longer the next one,
when what it chose is not one of the planner's options for the pair, or when what it chose
would start before the commit point (an earlier exit chosen late).

**A skip** auditions its short form: `skip_candidates` (2), no repairs, a `skip_deadline_s`
(2 s) deadline.

**Records** say whether a transition was auditioned or predicted, and carry both: the
prediction as before and the audition's note (candidates, their failures and measured hole
and jump, the repairs that made what plays). The audit's summary reports S15 also as
prediction against audition, and the audition against the audit.

## Consequences

- On the owner's music (system activity off, five seeds) 454 of 480 transitions met every gate
  without audition and 469 with it (30 repaired); the audition and the audit still disagree on
  10 (TX-04's record).

- An offline audit takes about one render (0.6 to 1.0 s on the dev Mac under load) per
  transition when the planner's pick passes, more when it does not.
- `PLANNER_VERSION` is 5: what plays can differ from the prediction's pick.
- `planner.audition.enabled = false` plays every transition as predicted, as before.
- What the meters do not judge (vocal lines unknown, keys unknown) audition cannot reject
  either; it is exactly as good as the scorecard.

## Amendment (M10, TX-05)

A vocal cut is repaired first by a later exit, then by an echo-out (ADR 0050): the planner
now knows the lines and its later exits follow them, so a later exit usually keeps the
family where the echo-out changed it.
