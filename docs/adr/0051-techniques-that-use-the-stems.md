# ADR 0051: Techniques that use the stems

Status: Accepted (2026-12-04). M10 TX-06. Extends ADR 0033 (families and variants), ADR
0034 (audition hears what will play) and ADR 0025 (clips that name stems).

## Context

Stems reached the planner as one flag (`PlanTrack.has_stems`) and one rule: in a synced
blend both vocals swap at the middle. Nothing in the planner traded parts, and the audit and
the audition rendered without stems, so a stem lane had no effect on what they measured: a
technique that used the stems could not be heard before it played, and S6 counted a vocal
that a lane had muted. The plan's V7 (share of transitions using a stem technique, at least
40 % at style 0.5 or more) was not computed.

## Decision

**Five families and one echo form** (`TemplateKind`; each states its intent, preconditions
and bar-by-bar shape in its doc comment):

| family | with stems | without stems |
|---|---|---|
| `vocal_safe_blend` | B's drums first, its music by the swap; A's vocal ends with the line it is singing at the middle, B's comes in on the next bar | B's mid band opens over the bar before its vocal is due, only where A sings nothing from then on and B nothing before |
| `part_swap` | drums over the first bar, bass at the middle (B's low end cut until then), music three quarters in or a beat after A's line ends, B's vocal a beat after A's | never offered |
| `drums_bridge` | A's bass, music and vocal leave at the middle as B's music and vocal arrive; A's drums carry the beat to the end, where B's drums and bass take over; no tonal overlap, so the key cost is 0 | never offered |
| `acapella_bridge` (outgoing, incoming) | outgoing: A's instrumental leaves at the middle, A's vocal sings over B to the end of its line, into an echo; incoming: B's vocal arrives over A's instrumental (A not singing), B's instrumental takes over at the middle | never offered |
| `half_double_time` | a blend at a 2 : 1 tempo fold, with the drums handing over at the swap | the same with the highs (hats) |
| `echo_out` with `vocal_only` | A's instrumental leaves over the build while the send opens, so the echo rings with A's vocal | never offered |

Where the parts change hands is one function (`templates::vocal_marks`), used by the
preconditions and the compiler alike: a handover never falls inside a vocal line (a line
edge within a quarter beat counts as on it). The low end (kick, bass) changes hands within
half a beat, the music over a beat, so bass lines and keys meet for no longer than that.

**The vocal-only echo-out stays on A's deck.** EN-02's split (the vocal on a deck of its
own) was the first form; the timeline refuses two clips of one song that both play the vocal
at once (EN-02's own rule), and the outgoing clip is the whole song. Leaving the instrumental
out over the build gives the same tail on one deck. A split would need the outgoing clip cut
at the build, which the compiled set's one-clip-per-song invariant does not allow.

**The audition and the audit hear the stems.** Offline renders load each track's stems for
the windows its clips' stem lanes need (`render_range_with_stems`, the engine's
`stem_windows`); the audition renders every clip of the transition (EN-02's added clips
too) and sums each song's decks for its own meter. With stems played, a vocal line counts for
S6 and S11 only where the song's vocal lane is up, and S9 (key clash) only where both songs'
pitched stems are up.

**V7** is computed (`SetScorecard::stems_used`): the share of transitions that are a stem
technique played with both songs' stems; gate 40 % at style 0.5 or more
(`SetGates::stems_used_min`).

**Prediction.** A part-trading family's curves count each part as a quarter of its song's
power (per-stem loudness is not in the analysis); with both songs' stems a stem technique
predicts no S6, and a drums bridge at most two beats of both songs audible for S9. The
audition measures what the prediction cannot.

## Consequences

- Stem families are offered only when both songs have stems (`has_stems`), and only for
  beat-matchable pairs (they are synced); a vocal-safe blend and half and double time also
  have stemless forms. With stems withheld, nothing that needs them is offered.
- Records written before TX-06 read as before: `vocal_only` defaults to false and
  `acapella` is absent.
- What these sound like is not known from measurements: listening items are in
  `docs/listening-checklist.md` (M10, TX-06).
