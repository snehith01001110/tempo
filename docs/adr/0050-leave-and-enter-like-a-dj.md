# ADR 0050: Leave and enter like a DJ

Status: Accepted (2026-12-04), amended 2026-12-05 (TX-13). M10 TX-05. Amends ADR 0022 (S10 for short families) and
ADR 0034 (the order of the repairs for a vocal cut).

## Context

Until TX-05 the planner left a song anywhere on a phrase start from a fixed share of its
length (`exit_from_fraction`, 0.5) and entered on a phrase start up to another share
(`entry_until_fraction`). It did not know where the vocals were: the lines from the stems or
Apple's analysis (AN-03, ST-06, ADR 0045) reached only the audit. A proxy for "something is
going on" (the body cost) stood in for them. In the default build, where Apple's vocal
activity is on, audition (TX-04, ADR 0034) then rejected 195 of 480 first picks on real
music for S6 (both songs singing) or S11 (a line cut), and repaired mostly to echo-outs: the
most used family's share rose to 61 % (V1, gate 40 %).

## Decision

**The planner reads the same vocal lines the audit judges** (`PlanTrack.vocal_lines`, filled
where the audit's lines are filled: `dj-cli` `stems::fill_activity`, and the audit's
`--vocals-from-truth` on fixtures). Prediction (`predict.rs`) computes S6 and S11 from them
with the audit's definitions (lines heard within 15 dB of body for S6; for S11, a line in
the beat before the outgoing song is gone, 20 dB under its body; an echo-out is exempt), and
a predicted S6 or S11 failure costs as any other predicted gate (`predicted_gate_cost`).
`planner.selection.vocal_clash_max_bars` mirrors the audit's gate.

**Exits follow musical events** (`planner.points`):

- **When:** from a minimum play time (`min_play_s`, 60 s) after the song is heard alone, and
  after its hook has been heard `hooks_heard` times (2), counted from the hook occurrences
  that end after that. This replaces `exit_from_fraction` for songs the rules can read; the
  style is fixed at these values until TX-10.
- **Where:** each candidate exit is scored by the event it follows, the best of: just after
  a hook (`after_hook`), a vocal line ended in the last `line_ended_beats` beats
  (`line_ended`), just before a breakdown (`before_breakdown`), at the end of a drop's
  phrase (`drop_phrase_end`). An exit inside a line scores nothing, and is then refused by
  the predicted S11 unless the family echoes the line out. The event score enters the
  existing exit score with weight `event_share`.

**Entries:** an intro with a beat (`intro_with_beat`), the top of a verse (`verse_top`), or,
for a family that declares a moment (today the cut on the one), straight onto a hook or a
drop, even beyond `entry_until_fraction`, when at least `late_entry_min_remaining_s` of the
song remains (`late_entries` of them, the loudest first).

**Short families may use half-phrase points** (`TemplateKind::is_short`: quick blend,
echo-out, cut on the one): they are 1 to 4 bars long and land on a half phrase as well as a
whole one. **S10 is amended (ADR 0022):** for these families it accepts the half-phrase grid.

**The misfit term** reads AN-01's mix-map facts: entering where nothing has drums, a pitched
entry under an unsure key, a vocal-first intro under a blend, leaving a blend where the
drums have stopped, an overlap running into the outgoing song's fade-out or quiet outro. It
is added to the `moment` part of the cost (with the cue score), so `CostParts` and its
schema do not change; the audit's "no phrase point" cause now also counts it.

**The fallback.** A song whose analysis knows no vocal lines, no hook and no event, or any
song with `planner.points.enabled = false`, is left and entered exactly as before TX-05.
A test plans a set both ways and compares them. When both songs' lines are known the body
proxy is dropped, since the lines say directly what it guessed.

**Repairs.** A predicted or audited vocal cut is repaired first by a later exit, then by an
echo-out (ADR 0034 listed the echo-out first); a later exit keeps the family.

## Consequences

- The planner and the audit can still disagree on S6 and S11 when the audit's lines are
  clipped to a clip's span or the momentary curves differ from the render; audition catches
  what is left.
- `PLANNER_VERSION` is 6.
- Htdemucs stems for the whole real-music library were not made (about 10 GB and hours);
  the real-music measurements use Apple's vocal activity (the default build). The planner
  reads lines from whichever source the audit uses, so stems change only the lines.
- The weights are first guesses, chosen so that an event outweighs a few LU of level but
  not a predicted gate; they are configuration and documented in `dj_core::config`.

## Amendment (2026-12-05, TX-13): a filter fade's entry stays in the entry window

A filter fade into a song that starts without a beat takes the latest phrase start of that
beatless stretch that leaves room for the shortest fade, so that the song's beat arrives as
the outgoing one leaves. In a song beatless for most of its length (an overture, an ambient
piece) that phrase start lay near the song's end: on the real set such songs were entered at
about 70 % of their length and played 17 to 36 s before the next transition, five of the
33 failing transitions of TX-11's runs were on or next to them, and the listener never heard
the song. The phrase start is now also at most where every other entry may be
(`selection.entry_until_fraction` of the song, unless the entry point itself is later), so
the fade lasts its usual length and the song keeps most of its length after it.
`PLANNER_VERSION` is 15.
