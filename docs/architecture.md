# Architecture

An automatic DJ engine: it analyzes a library of audio files, sequences a set, and mixes it live
on one Apple Silicon Mac wired to a sound system. An operator console in the browser (`ui/`,
ADR 0018) steers it over the API. Decisions are recorded in `docs/adr/`.

## Four separate problems

| Problem | When | Crate | Output |
|---|---|---|---|
| Analysis | offline, per track | dj-analysis (+ dj-library cache) | `TrackAnalysis`: beat grid, key, loudness, sections, cues |
| Selection | on every event | dj-planner | which track plays next |
| Transition planning | on every event | dj-planner | `TransitionSpec` (bars and beats), compiled to a `Timeline` |
| Rendering | real time | dj-engine (+ dj-dsp) | audio |

They meet only through the data types in dj-core. Analysis never knows about sets; the planner
never touches audio; the engine knows no music theory.

## The central contract: the Timeline

The planner compiles musical decisions into a `Timeline` in **output sample time** (ADR 0010):

- **Clips:** one track on one deck slot, with a `WarpMap` of monotone anchors
  `(output_sample, source_frame)`. The slope between anchors is the playback ratio. During
  beat-synced passages there is one anchor per beat, which also locks variable-tempo tracks
  to the master grid. An anchor may be a jump (`jump_to`, ADR 0025): a loop or a roll inside
  one clip, played as one continuous signal through the stretcher with a short crossfade.
  A clip may name the stems it plays (`sources`, EN-02): an acapella on one deck, its
  instrumental on another. One track may sound on two decks at once only over disjoint stems
  or disjoint spans of it, and a song split that way plays at its own tempo (ADR 0025).
- **Automation lanes** per clip: fader, isolator EQ low/mid/high, HPF/LPF cutoff, resonance,
  echo send/feedback/delay, pitch, and (M6) per-stem gains. Piecewise segments: linear,
  equal-power, exponential, hold.
- **Master lanes:** gain.

The engine only follows warp maps and lanes, so the identical code renders offline (faster
than real time, to WAV) and live. That makes mix quality testable in CI.

```
library ─▶ dj-analysis ─▶ TrackAnalysis ─┐
                                          ▼
 operator commands ─▶ dj-server ─▶ dj-planner ─▶ TransitionSpec ─▶ compile ─▶ Timeline
        ▲                ▲                                                      │
        │                └─────── engine snapshot (positions, ratios) ◀── dj-engine ─▶ audio
   browser UI ◀── /v1/events (status), /v1/library ── dj-server (API thread)
```

## Crates

```
dj-core       domain types, Config, Timeline, Decoder trait. No I/O. Everyone depends on it.
dj-dsp        real-time-safe DSP: isolator EQ, SVF filter, echo, limiter, smoothed gain,
              TimeStretcher (Signalsmith Stretch, vendored C++, computation split; ADR 0038).
              No allocation after construction.
dj-analysis   decode, loudness, beats, key, structure, descriptors, cues. Analyzer traits.
              Embeds models/MANIFEST.toml and verifies model files before loading them.
dj-library    SQLite (WAL): tracks, files, analyses, analysis jobs. Content hashing.
dj-planner    pair scoring, beam-search sequencing, templates, play_next / play_soon / skip,
              compilation to Timeline. Pure and deterministic.
dj-engine     decks, mixer, timeline executor, offline renderer, live output (AudioOutput).
dj-server     session state machine, command log (caller id, request id, idempotency key),
              persistence; HTTP/WebSocket API (M5), its JSON Schema, Host/Origin checks and
              the built UI served from memory (M7).
dj-cli        the `dj` binary: analyze, analyze-worker, render, play, serve, soak, config.
dj-fixtures   synthetic audio with exact ground truth. Test support; never in the binary.
```

## The UI (M7)

`ui/` is a React and TypeScript app built with Vite (ADR 0018). It is not a crate and needs
no Rust: Node builds it, and `dj serve --ui ui/dist` serves the result from memory on the
API's origin. The contract between the two is `schemas/api.schema.json`, generated from the
Rust wire types; `ui/src/api/types.gen.ts` is generated from that, and CI fails when either is
stale. The page reads `/v1/events` (status on change and a heartbeat every second) and
`/v1/library`, and sends commands to `/v1/commands`. It shares the Mac with the real-time
engine, so it ticks at most ten times a second and only while visible.

## Threads and processes

| Context | Priority | Does | Must never |
|---|---|---|---|
| Render thread | real-time | all DSP in 128-frame blocks, about 200 ms ahead, into an SPSC ring | allocate, lock, syscall, log, drop heap data |
| Device callback (CoreAudio via cpal) | real-time | copy from the ring, resampled and mapped to the device's rate and channels when they differ (ADR 0044); on underrun fade out over a few ms and count an xrun | anything else |
| Janitor | normal | drop objects retired by the render thread | |
| Loader threads | normal | decode whole tracks into memory as f32 at the engine rate before a deck may use them | stream from disk during playback |
| Control thread | normal | own session state, run the planner on every event, send timelines | touch audio buffers |
| `dj analyze-worker` child process | background QoS | claim jobs from SQLite, analyze, write results | share memory with the audio process |

Commands and new timelines reach the render thread over `rtrb` queues. Observers read engine
state from atomics or a triple buffer. A timeline swap happens atomically on a block boundary;
a transition that has started cannot be undone, only shortened.

## Analysis pipeline (M1)

Per track, cached by content hash, analyzer version, analysis-config fingerprint, decoder id
and beat tracker (ADR 0011):

1. Decode (symphonia, gapless), measure EBU R128 loudness and true peak, find silent head
   and tail.
2. Beats: Beat This! (full model when present, else small, else DSP) gives raw beats and
   per-beat downbeat evidence. Shared refinement snaps beats to a 1.5 ms onset envelope
   (attack-invariant), fits straight-line segments, interpolates through beatless passages
   with zero-weight beats, decides downbeat phase by a track-wide vote, resolves tempo octave
   and stores the alternate (ADR 0007).
3. Key: harmonic-percussive separation, tuning-corrected chroma, key templates; no key for
   percussive or atonal tracks (ADR 0004).
4. Structure: bar-synchronous features, self-similarity, checkerboard novelty, boundaries on
   downbeats with a 4/8-bar prior (ADR 0008).
5. Per-section descriptors (energy, has_beat, has_bass; vocal activity absent until stems) and
   roles (intro, low, high, outro).
6. Track energy and mix-in/mix-out cue candidates.

File tags (BPM, key) are stored as hints with their source; they never override analysis.

## Configuration

One versioned `Config` with sections `analysis`, `planner`, `engine` (ADR 0006). Only the
analysis section keys the analysis cache. Defaults are documented in the type, in
`schemas/config.schema.json`, and in `config/defaults.toml`.

## Fail-safes

- No valid plan near the end of a track: equal-power crossfade into the best available track.
- Dead-air guard: output below threshold for 2 s during playback forces the next track.
- Session state persisted every second; after a restart the engine fades in at the saved
  position.
- Device loss or a change of output device: reopen at a format the device offers, resample
  from the engine's rate in the callback when it differs, and keep pulling from the same ring;
  failed reopens back off and are reported in the status (ADR 0044).
- A track whose analysis failed for good stays playable with a plain crossfade only.

## Status

| Milestone | State |
|---|---|
| M0 skeleton | done: workspace, CI, cargo-deny, config, domain types, Timeline schema, traits, model manifest, fixtures, docs |
| M1 analysis | done: pipeline, library, `dj analyze` with background workers, report; acceptance in `docs/acceptance/m1.md` |
| M2 offline engine | done: dj-dsp blocks, decks with lead-aligned stretching (ADR 0013), timeline executor with swaps, limiter, `dj render`; acceptance in `docs/acceptance/m2.md` |
| M3 planner | done: templates, beat clock with tempo ramps, beam search, play_next/play_soon, loudness-aware fades (ADR 0014), `dj render --auto`; acceptance in `docs/acceptance/m3.md` |
| M4 live | done: live render ring with a mock and a CoreAudio output, live session (commit point, replanning, play_next/play_soon/skip, dead-air guard; ADR 0015), `dj play`, `dj soak`; acceptance in `docs/acceptance/m4.md` |
| M5 API | done: HTTP and WebSocket API (`dj serve`), command log, metrics, session snapshots and `--resume` (ADR 0016, `docs/api.md`); acceptance in `docs/acceptance/m5.md` |
| M6 stems | interfaces done and exercised with synthetic stems: `StemStore`, vocal activity, stem playback, vocal handover and pricing (ADR 0017); no separator ships; acceptance in `docs/acceptance/m6.md` |
| M7 UI groundwork | done: API schema and generated types, status for screens, `/v1/library`, `dj serve --ui`, Host/Origin checks (ADR 0018–0020), the `ui/` app (client, live store, design kit, shell, Now Playing), end-to-end tests with an audio smoke check; acceptance in `docs/acceptance/m7.md` |
