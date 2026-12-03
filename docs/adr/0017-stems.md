# ADR 0017: Stem interfaces

Status: Accepted (2026-12-01); amended by 0024 (separators, research-only models, two builds)

## Context

M6 asks for interfaces only:
- `StemSeparator`;
- stem storage;
- per-stem lanes;
- vocal activity from stems;
- stem-aware templates.

No separator can ship: the commercial status of the usable pretrained weights is unresolved
(ADR 0002). Every transition must keep working with EQ and filters alone. Stems may only add
to that.

## Decision

**Data.** `StemAudio` (dj-core) holds planar stems at one rate. Summed, they reproduce the
track. The analysis `Stems` type is an alias of it. `StemSeparator` (dj-analysis) produces it.
No implementation ships.

**Storage.** The `StemStore` trait keys stems by track and separator id; stems from another
separator are a separate entry. `FsStemStore` (dj-library) writes one checked binary file per
stem, atomically, and reports corrupt entries rather than guessing.

**Vocal activity.** With a vocal stem, each section's activity is the vocal stem's share of
all stems' energy over the section, mapped linearly from `vocal_share_silent` (0) to
`vocal_share_full` (1). These are analysis parameters, so they key the cache. Without stems
the field stays `None`, and nothing pretends to know.

**Playback.**
- `MediaLibrary` carries optional `StemBuffers` per track, at the engine rate.
- A deck plays the gain-weighted sum of a track's stems only when its clip has stem lanes and
  those stems are loaded. Otherwise it plays the mix, so stem lanes are harmless without a
  separator.
- Stem gains are smoothed like every other parameter. The stretcher's input uses the gains at
  each block's start (128 frames), which is finer than any musical fade.

**Planning.**
- `PlanTrack::has_stems` says whether stems are available for playback.
- Synced blends between two such tracks compile a vocal handover: A's vocal lane falls to
  zero by the overlap's midpoint, and B's rises only after it. Two vocals never overlap,
  whatever the sections are.
- With known vocal activity but no playable stems, overlapping two singing sections costs
  `vocal_overlap_penalty`. The planner then prefers a shorter or unsynced technique: measured,
  a 124 → 125 BPM pair moves from a long blend to an echo-out.
- Without either, the body-overlap proxy (ADR 0014) stays.

## Consequences

- Turning stems on needs only a separator: run it in analysis, store with `FsStemStore`,
  fill vocal activity, and load stems into `MediaLibrary` next to the mix. Nothing else
  changes.
- Separated stems roughly quadruple a track's memory during playback. They are loaded only
  for tracks in the engine's window, like the mix.
- Wiring a separator into `dj analyze` and stem loading into `dj play` waits for a separator
  whose weights may ship (backlog).
