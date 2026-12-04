# ADR 0052: Tease and recall, and the loop-in

Status: Accepted (2026-12-04). M10 TX-08. Extends ADR 0025 (warp jumps, added clips), ADR
0033 (families and variants), ADR 0034 (audition hears what will play) and ADR 0051
(techniques that use the stems).

## Context

EN-01 gave the engine loops (jump anchors in a clip's warp map) and EN-02 gave the compiled
set added clips (a tease, an acapella, a loop) beyond the one clip per song in the order.
Nothing planned either. AN-04 found each song's hook and its strongest bars; nothing used
them before the song arrived. A song that opens at full band (no intro, drums from the first
bar) could only be entered by cutting or by blending its full band under A's.

## Decision

**Two families of their own** (`TemplateKind::TeaseRecall`, `TemplateKind::LoopIn`; each
states its intent in its doc comment). Both are synced at a ratio of 1 and are planned only
between songs of one beats-per-bar, never in a skip (express or window).

**Tease and recall.** 4 to 8 of B's strongest hook bars (AN-04's `strongest`) play under A,
16 or 32 bars before the real transition, on a third deck: it needs four decks
(`engine.decks >= 4`) and is the added clip `ClipRole::Tease`, so the compiled set keeps its
invariants (clip k plays `order[k]`; a tease is of the incoming song and ends before its
real entry). It rises equal-power to `planner.tease.level` and fades over `fade_beats`, its
low end cut (A's bass is the only bass). The real entry is the hook itself or a phrase start
before it, for B's first `occurrences` hooks with `remaining_s` of the song after them; the
transition is a blend of `blend_beats` with the bass swap in the middle. Voices: if A is
silent over the tease, B's vocal stays; else with B's stems the tease plays B without its
vocal (`/no-vocal`); else only unsung hook bars may be teased; otherwise no option.

**The tease belongs to its transition.** The transition's `start_s` is the tease's start, so
the session commits the whole transition (tease and entry) at once, the audition renders and
measures both, and the record holds the tease clip with its role. The audit's S1 (hole)
spans from the tease to the end; S2 (jump) is measured from the real entry
(`TransitionMeasure.main_start_s`) so the tease is not counted as B's arrival. B's vocal
lines include the tease's (less what its stems silence), so S6 sees a tease that sings.

**Loop-in.** For a song whose mix-map intro is full band or vocal first, at a mix point that
is a phrase start with drums after it, one bar of B loops `passes` times (4 or 8) under A
(one jump anchor per wrap), then B releases into the song over `release_beats`. The loop
rises over its first bar to `planner.loop_in.level` (`stems_level` with stems), its low end
cut until the release; with B's stems it is B's drums alone and B's bass, music and vocal come
in at the release. Without stems the looped bar must be unsung. A's low end leaves over the
beat before the release and A fades over the release. The prediction models the loop.

**Variety.** Each counts as its own family against repetition and as half a moment against
the moment budget (`TemplateKind::moment_weight`); the set scorecard's V4 counts them as half
a moment and V8 counts a tease as a wow.

**Skip.** A skip before a tease has begun drops it; a skip during it fades it over 0.25 s.

## Consequences

- The planner version is 10.
- A tease takes a deck: with three decks no tease is offered. A loop-in takes none.
- A tease commits its transition 16 to 40 bars earlier than a blend would; requests that
  arrive in that time wait for the next transition.
- Known limitation: a skip during a tease's gap still runs the session's short form of the
  committed transition (A holds its level until B's real entry, then fades: ADR 0026's
  TX-12 amendment); the tease is dropped or faded, never cut. A skip there waits for that
  entry, which may be later than the skip's wait at slow tempos.
- The loop-in's S7 can only be judged when the loop's hits rise above `MIN_HIT_RISE_DB`; on
  the fixtures, B's drums stem with its low end cut is judged only when B is an instrumental.
