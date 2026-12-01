# ADR 0014: How the planner sequences and builds transitions

Status: Accepted (2026-12-01)

## Context

The brief fixes the planner's rules (phrasing, beatmatching limits, one bassline, harmonic
mixing, energy arc, seven templates, beam search, `play_next`/`play_soon`/`skip`). It leaves
open how tempo moves during synced transitions, how pairs are costed, how `play_soon` decides
whether a bridge is worth it, and how fades are shaped. M3's acceptance measures the render
(short-term loudness within ±3 LU across each transition), so fades have to be loudness-aware.

## Decision

**Transitions around a pivot.** A `TransitionSpec` names a moment of A and a moment of B that
play together. Synced templates overlap from the pivot; echo-out stops A's dry signal there;
a cut switches there.

**One beat clock per synced transition.** Master beat `m` is A's beat `a0 + m` and B's beat
`b0 + r·m` (`r` = 1, 2 or ½ after half/double-time matching). The output length of each
master beat interpolates harmonically between the two tracks' local beat periods along a ramp
covering the overlap. If moving tempo from A's to B's within the overlap would exceed
`ramp_max_change_per_bar`, the ramp extends evenly before and after it, in whole bars. Outside
the ramp each track plays exactly natively (two-anchor warp segments with ratio 1, which the
engine renders on its bypass path); inside, every beat has an anchor, which also locks drifting
grids. A transition is feasible only if no playback ratio leaves `sync_with_ramp_max` on any
beat, including local tempo wobble.

**Pair cost** = tempo gap + energy-arc fit + transition cost. The transition cost is the
template's base cost, key clash × key confidence × the template's tonal overlap, cue quality,
and a penalty for overlapping two tracks' main bodies (the vocal-clash proxy until stems
exist). Pitch shifts of ±1 semitone are tried only for synced templates and only to resolve a
clash; the shift then stays on B for as long as it plays. Every template is tried at the best
three exit cues of A and entry cues of B; `PlainCrossfade` is always feasible, so a pair always
has a plan.

**Sequencing.** Beam search (width 8, 3 tracks ahead) over a candidate pool (24 per step,
chosen by a cheap tempo/key/energy pre-score) so planning time stays bounded on large
libraries. Artist separation is a hard rule unless nothing else is left. Ties break by track
id. Plans are recompiled from scratch, so the past always compiles identically.

**Requests.** `play_next` puts the track at the front of a forced queue. `play_soon` takes the
direct transition unless a route with at most `within − 1` bridges improves the *worst*
transition by `play_soon_bridge_margin` (a bad transition is what a bridge exists to avoid;
total cost would always penalize extra steps). The deadline holds by construction.

**Loudness-aware fades.** The planner predicts levels from each analysis' short-term loudness
curve, after loudness normalization:
- A's fader follows an equal-power fall, but is held up wherever B cannot carry the mix to
  within 1.5 LU of a target moving from A's level to B's. Until the bass swap, B's
  contribution counts as zero, because its low end is cut.
- The bass swap happens at the overlap's midpoint, or later at the first bar where B's own
  level can carry the mix, at the latest on the overlap's last beat (B's drop). B reaches full
  level over the swap.
- A filter fade into B's beatless intro ends exactly where B's beat starts. It is chosen only
  if that intro is at most `filter_fade_max_dip_lu` quieter than its neighbours.

## Consequences

- With a quiet intro, A plays on until B's main section and leaves over the last beat (a "drop
  swap") instead of fading early into a hole. Whether that always sounds intended needs ears
  (listening checklist).
- Filter fades are rarer: many beatless intros are too quiet to carry a room on their own.
- Predictions ignore spectral detail (the effect of EQ kills and filter sweeps on loudness),
  so the margins are deliberately conservative. Measured margins on the fixture set: 1.0 to
  2.3 LU depending on the analysis path.
- `CutOnOne` is rarely chosen: by default it costs about the same as an echo-out, which wins
  ties. Tuning is configuration, not code.
