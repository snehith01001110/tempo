# ADR 0045: Apple's activity analysis as the sellable build's ears

Status: Accepted (2026-12-03). Extends ADR 0024 (separators and the two builds) and AN-03's
activity sources; amends ADR 0006 (what keys the analysis cache: nothing here does).

## Context

The sellable build has no splitter that may ship (ADR 0024), so before ST-06 it had no idea
where a song sings: our own split knows the low band only, and every vocal-aware decision fell
back to "unknown". macOS 27 ships `MusicUnderstanding.framework`. Its interface, read from the
SDK on the development Mac (`MacOSX27.sdk`, `swift-interface-format-version 1.0`, user module
version 13) and from Apple's documentation, is a `MusicUnderstandingSession` made from an
`AVAsset` (or a stream of buffers) whose `analyze(for:)` returns, among rhythm, key, loudness,
pace and structure, an `InstrumentActivityResult`: for each of `vocal`, `drum`, `bass` and
`other`, `activity` (time-stamped values from 0, absent, to 1, fully active) and `ranges` (the
spans where the instrument was detected). It gives no audio.

The smallest program that could fail (a Swift file, `target/st06/probe.swift`, not kept)
showed on this Mac (macOS 27.0.1, build 26A434):

- Activity every 50 ms (a 2-minute fixture: 2,415 frames per instrument), for all four.
- 3.8 s for a 2-minute fixture under load average 25; 0.48 s for a 46 s real song; peak
  150 MB resident.
- The same values on two runs of the same file (only the dictionary's order differs).
- On the fixtures, `vocal` is 0 throughout: the fixtures' synthetic voices are not voices to
  the framework, as they are not to htdemucs (ST-02, where they land in "other").

## Decision

**A bridge, not a dependency.** `crates/dj-cli/swift/music_understanding.swift` exposes three C
functions (`dj_mu_available`, `dj_mu_instrument_activity` returning JSON, `dj_mu_free`). The
build script compiles it with `swiftc` into a static library when the `system-analysis`
feature is on (default) and the SDK has the framework; the framework is weakly linked, so a
binary built on macOS 27 still starts on 26 and answers "absent" there. Where the SDK lacks it
(CI's macOS 26 runner) the bridge is left out (`cfg(dj_music_understanding)` unset) and every
call answers "not in this build". The `unsafe` calls live in `crates/dj-cli/src/ffi/
music_understanding.rs` (AGENTS.md).

**Asked once, in a worker process, and stored.** The analysis worker asks the framework right
after a track's beat analysis; tracks analysed earlier (cache hits) get their answer from one
worker after the jobs (`analyze-worker --system-activity-for <dir>`). A fault inside Apple's
code ends a worker, never the process that plays. The answer is stored per track and source
(`system_activity` table, `ActivityFrames`: activity quantized to a byte per 50 ms frame, the
ranges, the OS build as provenance) under `apple-music-understanding:1`, and is not asked again
when macOS changes: a library's analysis stays stable. It is not part of the beat analysis and
does not key the cache.

**Read per beat at a set's start, as the second source.** `fill_activity` takes, in order: the
stems layer (personal build); else Apple's stored answer (`analysis.stems.system_activity`, on
by default); else our own split. Per beat, each instrument's activity is the mean of the
frames that start inside the beat; vocal lines are runs of beats whose vocal activity reaches
`line_on`, as for a vocal stem (lines from the framework's detected ranges were tried and put
line edges further from the vocal stem's: 10 of 143 within a beat, against 66). Grade
`analysis`; the source id carries the OS build. The vocals known, the hook and section labels
are made again, as with stems; the drums decide a section's `has_beat`; the audit's S6 and S11
take the same lines.

**The gate is judged on real music.** ST-06 says to use the source for S6, S11 and
vocal-aware mix points only if its agreement reaches 80 %. Measured:

| Against | Agreement | Sung found |
|---|---:|---:|
| The fixtures' exact vocal lines (8 fixtures, 19,380 frames of 50 ms) | 33.8 % | 0.0 % |
| The vocal stem (htdemucs), real set, 7 songs, 4,342 beats | 86.0 % | 66.6 % |

The fixtures' voices are synthetic tones that no trained model hears as a voice, so the
fixture number measures the fixtures, not the framework. The real set, against the
personal build's vocal stem, is the measure of what a buyer's music gets: it passes, so the
source is used. The fixture number is recorded under "Not met" and the fixture tests of the
vocal paths keep using the exact stems (AN-03). The real sample is small (the 7 separated
songs); the question goes on the listening checklist.

**The seat for a licensed splitter.** `analysis.stems.separator = "licensed"` names where a
vendor's on-device library would go behind `StemSeparator` (id `licensed:<vendor>:<sdk
version>:<model hash>`, grade `playback`, may ship); today it answers "no licensed separator in
this build". Nothing vendor-specific is written; `docs/release/stem-vendors.md` says what a
library must offer and what the owner should ask for.

## Consequences

- The sellable build on macOS 27 has vocal lines, vocal-aware mix points, drums per section
  and a hook made with the vocals, with no stems and no model file. On older macOS, or a build
  without the bridge, it is as before.
- Analysis takes about 0.7 s more per track (107 real songs in 74 s from one worker at load
  average 73 to 29; peak 391 MB); 67 kB stored per track.
- The framework's results are Apple's: a later macOS may answer differently. Stored answers do
  not change; a library rebuilt on another OS may. The OS build is in each answer.
- What is played on fixtures can differ between a Mac with the framework and one without (it
  hears no voice in the fixtures' synthetic singing, so their vocal lines become "none"
  instead of "unknown"). Tests that compare a run with a record pin
  `analysis.stems.system_activity = false` (the M8 scorecard), as they pin the beat tracker.
- Swift becomes a build step of `dj-cli` (with `swiftc` from the Command Line Tools). The app
  bundle (RL-06) builds its own Swift separately; both need only the system toolchain.
- Apple's terms for the framework are the SDK's; no separate licence or model download. The
  question goes to counsel with the others (RL-09).
