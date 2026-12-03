# ADR 0030: The host UI: two surfaces, drawing, time

Status: Accepted (2026-12-02). Amended by ADR 0031 (2026-12-03): one screen, the show, a
pulse within limits, one theme.
Amends ADR 0018. Plan: `docs/host/plan.md`, section 4, HU-08 to HU-21.

## Context

The owner asked for a host UI that shows the songs being chosen and aligned, waveforms and
later stems, "programmatic and scientific", and as intuitive as Robinhood. It must not
disturb the audio on the same Mac.

## Decision

- **Two surfaces.** The control screen (`#/`) on the Mac's own screen; the room display
  (`#/display`) on the TV, opened from the control screen as its own window. Each has its own
  connection to the engine. The display shows no control, rating or error other than a lost
  connection.
- **Scenes are pure.** Every display scene (Solo, Reveal and its five steps, Mix, Settle,
  Idle, Analysing, Stopped, Lost) and the renderer are functions of data and an output time.
  The mock-ups (`#/mock/<scene>` in kit builds) are those scenes frozen on recorded data;
  wiring them live adds a clock and a director, not new drawing.
- **One encoding.** Lane colours mean a kind of sound and nothing else (`--lane-bass`
  `#ff6a4d`, `--lane-other` `#35d6a4`, `--lane-drums` `#5aa9ff`, `--lane-vocals` `#ffd166`);
  bands use the stem slots until stems exist (low = bass, mid = other, high = drums). Lanes
  are always labelled. Tests hold each lane at 3:1 or more on every dark surface and every
  pair at least 20 ΔE apart under simulated protanopia and deuteranopia. Numbers are tabular,
  with a unit and a fixed precision; unknown is "—".
- **Type.** System fonts only (`system-ui`, `ui-monospace`); the usual font licence (OFL) is
  not on the allow list. The display's sizes follow the screen height (`--display-*`), with a
  5 % safe area.
- **Motion.** `--motion-press` 100 ms, `--motion-move` 240 ms, `--motion-scene` 600 ms, one
  landing curve; all zero with Reduce Motion. Nothing pulses on the beat; the beat is seen as
  the grid passing the playhead.
- **Drawing.** Our own Canvas 2D code, no library (the usual waveform libraries are LGPL or
  GPL): peaks computed by the engine, only the visible window drawn, mirrored bars per lane,
  beat ticks and numbered bar lines. Bar numbers are drawn on the canvas (a deviation from
  "words in the DOM": they must move with the grid, and sixteen short labels a frame are
  cheap). The renderer sits behind one function (`drawDecks`) so a WebGL or worker version
  can replace it if HU-21's budget is missed.
- **Time.** The display follows `heard_s` (ADR 0028 era, HU-07), not the rendered time.

## Consequences

- The control screen is built (`src/control/`) and shown on the mock-up page; it replaces
  today's Now view once the owner has looked (HU-17).
- What only eyes can judge is on `docs/ui/visual-checklist.md`.
