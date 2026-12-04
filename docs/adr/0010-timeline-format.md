# ADR 0010: Timeline JSON format

Status: Accepted (2026-11-30); amended by ADR 0025 (a warp anchor may be a jump: the source
may move at an anchor marked as one)

## Context

The Timeline is the only thing the engine executes, and both M2 (offline engine) and M3
(planner) build on it. It must be exact, unambiguous and stable before either starts.

## Decision

- **Time:** output positions are `u64` samples at the timeline's sample rate, counted from
  session start. Source positions are `f64` frames of the track as the engine loads it (decoded,
  then resampled to the output rate), with frame 0 at the first decoded frame. That is the same
  origin analysis uses.
- **Clips:** a clip is one track on one deck slot. It owns the deck from its first warp anchor
  until the next clip on that deck starts. Its lanes may extend past its last anchor (echo
  tails) but not into the next clip. Clips on one deck may not overlap.
- **Warp maps:** at least two anchors, strictly increasing in both coordinates, linear between
  anchors. Every segment's playback ratio must be within the engine's hard limits (0.5 to 2.0
  by default); the planner applies its tighter musical limits. The deck is silent outside the
  anchor span.
- **Lanes:** at least one point, strictly increasing in time. Each point carries the shape of
  the segment that starts at it: linear, equal-power, exponential (positive endpoints only) or
  hold. Values hold before the first and after the last point. An absent lane means the
  parameter's neutral value (filters: bypassed). Value ranges are checked per parameter.
  `echo_send` requires `echo_delay_samples`.
- **Units in lanes:** gains are linear amplitude (1.0 = unity, 0.0 = kill). Filter cutoffs are
  in Hz, echo delay in output samples, pitch in semitones. The engine never sees beats or BPM.
- **Stems:** per-stem gain lanes are in schema version 1 so M6 needs no format change. The
  engine ignores them until then.
- **Exactness:** `serde_json` with `float_roundtrip`. A property test checks that random valid
  timelines survive a JSON round trip bit for bit, and that re-serializing gives identical
  text.
- **Schema:** `schemas/timeline.schema.json` is generated from the Rust types (schemars), and
  `schemas/examples/timeline-blend.json` is generated from a test. Tests fail if either drifts.
  `schema_version` is 1. Any change that alters the meaning of existing JSON bumps it.
- Reference evaluators (`WarpMap::source_at`, `AutomationLane::value_at`,
  `CurveShape::interpolate`) define the semantics. The engine's incremental evaluators are
  tested against them.

## Consequences

- The engine can validate a timeline before swapping it in and reject it without touching
  audio.
- Rendering never depends on how the planner derived a timeline, so offline renders reproduce
  live sets exactly.
