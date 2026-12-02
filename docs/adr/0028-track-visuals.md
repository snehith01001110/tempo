# ADR 0028: Track visuals: waveform, detail, artwork

Status: Accepted (2026-12-02). Plan: `docs/host/plan.md`, HU-01 to HU-03.

## Context

The host UI draws each song: a scrolling waveform, its beat grid, sections and mix points,
and its artwork. None of it was served. The engine and the browser share one Mac, so
whatever serves it must stay off the audio path and off the control loop.

## Decision

- **Waveform.** Three lanes, the mixer EQ's own bands (split with the same Linkwitz-Riley
  isolator at `engine.eq.low_mid_hz` and `mid_high_hz`), so a lane is exactly what that EQ
  band controls: when the DJ cuts the bass, the LOW lane is what goes. One byte per point,
  `round(255 · sqrt(peak))`, every `visuals.frames_per_point` (256) frames at the engine's
  rate: about 188 points a second, 135 KB for a four-minute song. Stems add the lanes drums,
  bass, vocals, other later (HU-22).
- **Made by the live loader**, the first time a track is ever loaded, from the audio it has
  just decoded (nothing decoded twice, nothing analysed again), before handing the track
  over (about a fifth of a second). Stored in the library database (`waveforms`, keyed by
  version, rate, points and crossovers). A set never waits for one. The analysis worker does
  not make them: a song's waveform exists from its first play. (Simpler than two writers;
  revisit if a screen needs waveforms of songs never played.)
- **Detail** (`GET /v1/tracks/{id}`): beats, bars, phrase starts, sections, cues, the mix map,
  a loudness overview from the 100 ms blocks the analysis already holds, and what the planner
  may do with it in plain words. Built in memory when a set starts.
- **Served off the control loop.** The control loop hands the API, once per set, the details
  and functions that read waveforms (the library database, its own connection, in WAL mode)
  and artwork (HU-03), which the API runs on the blocking pool. ADR 0016's rule for commands
  is unchanged.
- **Caching.** A waveform fetched with `?v=<key>` is immutable for a year.

## Consequences

- A screen shows a waveform for a song once it has been loaded to play; before that the
  endpoint answers 404 and the screen draws the overview from the detail instead.
- Changing the crossovers or the points makes new waveforms on the next load.
