# Architecture

An automatic DJ engine: it analyzes a library of audio files, sequences a set, and mixes it live
on one Apple Silicon Mac wired to a sound system. The console in the browser (`ui/`, ADR 0018),
which is also the show (the music drawn as a landscape, ADR 0031), steers it over the API. As an
app, a Swift shell starts the engine as a child process and shows the console in a window
(`app/`, ADR 0040). Decisions are recorded in `docs/adr/`.

## Two builds (ADR 0024)

| | Personal build | Sellable build |
|---|---|---|
| Made with | `--features research-models`, and `analysis.stems.allow_research_models = true` | default features; `scripts/release` refuses anything else |
| Stems | `htdemucs` on rten (research-only weights, `models/MANIFEST.research.toml`) | none that play; a seat for a licensed splitter (ADR 0045) |
| Vocal activity | from the vocal stem | Apple's activity analysis on macOS 27 and later (ADR 0045) |
| AAC and ALAC | either decoder | the system's decoder only (ADR 0039) |
| Distributed | never | signed and notarized once the owner has an account (ADR 0040) |

Every technique that uses stems has a stemless form or falls back, so a set never waits for
stems in either build. `scripts/release-check` and `scripts/release --check` prove a bundle is
the sellable build (ADR 0048).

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
  echo send/feedback/delay and hold, reverb, varispeed (brake and spin-back), pitch, and
  per-stem gains (drums, bass, vocals, other). Piecewise segments: linear, equal-power,
  exponential, hold. The planner writes every lane it uses through helpers, and stages gain
  at compile time so three or four decks keep their headroom (ADR 0046).
- **Master lanes:** gain, and the riser (ADR 0025).
- **Added clips with roles** (tease, acapella, loop) belong to their transition (ADR 0025,
  0052).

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
dj-dsp        real-time-safe DSP: isolator EQ, SVF filter, echo, reverb, limiter, smoothed
              gain, TimeStretcher (Signalsmith Stretch, vendored C++, computation split and
              staggered across decks; ADR 0038, 0046). No allocation after construction.
dj-analysis   decode (symphonia; AudioToolbox for AAC and ALAC, ADR 0039), loudness, beats,
              key and notes per beat, structure and musical events, band levels, vocal
              activity, sound character, cues and the mix map; the separator (htdemucs,
              personal build only). Analyzer traits. Embeds models/MANIFEST.toml and verifies
              model files before loading them.
dj-library    SQLite (WAL): tracks, files, analyses and a summary per track (ADR 0054),
              analysis and stem jobs, the stem store (16-bit FLAC). Content hashing.
dj-planner    song choice with style, variety and links (ADR 0033, 0036), the mashup map
              (ADR 0035), templates with parameters, prediction, audition candidates and
              repairs (ADR 0034), play_next / play_soon / skip, compilation to Timeline. Pure
              and deterministic.
dj-engine     decks (up to four), mixer, effects, timeline executor, offline renderer, live
              output (AudioOutput) on a real-time thread in the device's workgroup (ADR 0038).
dj-server     session state machine, command log (caller id, request id, idempotency key),
              persistence; HTTP/WebSocket API with a token and a rate limit (ADR 0016, 0019),
              its JSON Schema, Host/Origin checks, the built UI served from memory, the
              licences sheet's notices and the licence state (off by default).
dj-audit      the transition audit: meters, per-transition and per-set scorecards, report,
              and the audition's render-and-check (ADR 0022, 0034).
dj-licence    the licence file and trial (Ed25519, offline), compiled in only with the
              `licence-check` feature, which no build enables by default (ADR 0040).
dj-licence-sign  the owner's tool that writes licence files; never bundled.
dj-cli        the `dj` binary: analyze, analyze-worker, separate, render, audit, feedback,
              play, serve, soak, bench, config, licenses.
dj-fixtures   synthetic audio with exact ground truth. Test support; never in the binary.
```

## The UI (M7, M9, M10)

`ui/` is a React and TypeScript app built with Vite (ADR 0018). It is not a crate and needs
no Rust: Node builds it, and `dj serve --ui ui/dist` serves the result from memory on the
API's origin. The contract between the two is `schemas/api.schema.json`, generated from the
Rust wire types; `ui/src/api/types.gen.ts` is generated from that, and CI fails when either is
stale. The page reads `/v1/events` (status on change and a heartbeat every second) and
`/v1/library`, and sends commands to `/v1/commands`, each with the token the engine printed
or the app handed it (RL-05). It shares the Mac with the real-time engine, so its data ticks at
most ten times a second and only while visible.

The console is one screen, the show (ADR 0031): a pure scene description of the music as a
landscape (`ui/src/show`), projected and drawn by WebGL2 with a Canvas 2D fallback and a
governor that steps quality down when frames run late. Controls appear on input and fade; the
inspector, library, set log and health slide over it. `#/display` is a clean feed of the same
scene for a second window. Scenes are pure functions of data and an output time, so frozen
frames, the mock-ups (`#/mock`) and the tests draw exactly what the live console draws.

## Threads and processes

| Context | Priority | Does | Must never |
|---|---|---|---|
| Render thread | real-time (time-constraint policy, joined to the device's audio workgroup; ADR 0038) | all DSP in 128-frame blocks, about 200 ms ahead, into an SPSC ring | allocate, lock, syscall, log, drop heap data |
| Device callback (CoreAudio via cpal) | real-time | copy from the ring, resampled and mapped to the device's rate and channels when they differ (ADR 0044); on underrun fade out over a few ms and count an xrun | anything else |
| Janitor | normal | drop objects retired by the render thread | |
| Loader threads | normal | decode tracks in pieces into memory as f32 at the engine rate before a deck may use them, each song once, shared by `Arc`; stems as windows where a stem lane moves (ADR 0037, 0047); blocks of 8 MB or more go back to the system when freed (ADR 0049) | stream from disk during playback |
| Control thread | normal | own session state, run the planner on every event, audition the next transition (render, check, repair; ADR 0034), send timelines | touch audio buffers |
| Heavy jobs of the live process (audition, measuring played transitions, separation) | utility | one at a time while a set plays (ADR 0037, 0043) | run beside another heavy job |
| `dj analyze-worker` child process | background QoS while a set plays, utility otherwise | claim jobs from SQLite, analyze in pieces, write results; as many workers as memory allows; ends with its parent (ADR 0055) | share memory with the audio process |

A set starts on the first tracks analysed and the rest join it as they arrive (ADR 0037).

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
5. Per-section descriptors (energy, has_beat, has_bass, vocal activity) and roles (intro,
   low, high, outro); band levels per beat and repeated sections (AN-01); musical events:
   builds, drops, breakdowns, section labels and the hook (ADR 0032); notes per beat and the
   key's margin (AN-05); a sound character and title words (AN-06).
6. Track energy, mix-in/mix-out cue candidates and the mix map (ADR 0023).

Vocal activity and vocal lines come from whichever source the build has: the vocal stem
(personal build), Apple's activity analysis (sellable build on macOS 27 and later), or none
(ADR 0045). Stems are separated by a background job, stored as 16-bit FLAC (three stored, the
fourth derived so the four sum to the file), and arrive mid-set as a logged input (ADR 0043).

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
- A transition whose audition finds no passing candidate plays the cheapest repair or the
  planner's pick by prediction; audition never delays the audio (ADR 0034).
- Stems late or missing: the transition replans to its stemless form (ADR 0047).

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
| M8 transitions and skip | done: the transition audit and scorecard (ADR 0022), the mix map (ADR 0023), skip as a request (ADR 0026); acceptance in `docs/acceptance/m8.md` |
| M9 feedback and host UI | done: transition records, ratings with reasons, signals, report and benchmark (ADR 0027), the control screen and room display (ADR 0028–0030); acceptance in `docs/acceptance/m9.md` |
| M10 the show | done, with a "Not met" list: the two builds and stems (ADR 0024, 0043, 0045, 0047), musical events, techniques with parameters, variety, audition, stem techniques, mashups, teases, big moments, style and links (ADR 0032–0036, 0050–0053), memory and real-time work for an 8 GB Mac (ADR 0037, 0038, 0046, 0049, 0054), the show (ADR 0031), the app, the sellable build and its proof (ADR 0039–0041, 0048); acceptance and the "Not met" list in `docs/acceptance/m10.md`, hand-over in `docs/m10/handover.md` |
