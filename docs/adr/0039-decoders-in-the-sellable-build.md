# ADR 0039: Decoders in the sellable build

Status: Accepted (2026-12-03). Amends ADR 0009 (the decoder abstraction).

## Context

Store-bought tracks are often `.m4a`: AAC-LC, HE-AAC, or ALAC. symphonia, the only decoder so
far, decodes AAC-LC without gapless trimming and no HE-AAC at all (ADR 0009). Separately,
compiling an AAC decoder into the product makes it, in the patent pool's terms, a decoder
product that is licensed per unit; decoding through the one the operating system already ships
is the route with the least exposure (a question for counsel, `docs/release/questions-for-counsel.md`;
nothing here is legal advice). The sellable build is for macOS 26 and later on Apple Silicon
(`docs/m10/5-release.md`).

The smallest program that could fail came first (RL-01): a C program on `ExtAudioFile` decoded
AAC-LC, HE-AAC and ALAC made by `afconvert` from the same source, gave identical checksums from
run to run, and trimmed the encoder delay and padding from the file's packet table: every
decode was exactly the source WAV's length (macOS 27.0.1, build 26A434).

## Decision

**One table decides who reads a file** (`dj_analysis::decode::ROUTES`, by extension):

| Files | Decoder |
|---|---|
| `mp3`, `wav`, `flac`, `ogg`, `aif(f)` | symphonia, compiled in |
| `m4a`, `mp4`, `aac`, `alac` | the system: AudioToolbox's `ExtAudioFile` (`AudioToolboxDecoder`) |
| `m4p` | refused: protected |

`FileDecoder` applies the table and is what every caller uses (analysis workers, the engine's
loaders, render, audit, stems), so analysis and playback see the same samples.

**No AAC decoder in the sellable build.** symphonia is compiled without its `aac` feature. The
`dj-analysis` feature `symphonia-aac` adds it back, for a system without AudioToolbox; no build
we distribute enables it. `crates/dj-cli/tests/sellable_build.rs` reads the resolved dependency
features of the default `dj-cli` build (`cargo tree`) and fails if `symphonia-codec-aac` is in
them; on a system without AudioToolbox and without the feature, AAC files are reported as
unsupported. symphonia's MP4 reader (the container, not the codec) still reads `.m4a` tags.

**The system decoder.** Decoding is to 32-bit float at the file's own rate and channel count
(no resampling or mixing in AudioToolbox); `ExtAudioFile` trims the priming and remainder frames
the packet table records, so the decoded length is the source's. Only in `decode/ffi.rs`
(`unsafe`, each block with `// SAFETY:`); off macOS it reports "not available".

**The same file decodes to the same samples, whoever asks.** Measured while building it:
AudioToolbox's float results depend on where the caller's stack happens to be. The same AAC-LC
or HE-AAC file decoded from call depths a few frames apart differed in the last bits of most
samples (at most 4e-7), every fourth depth. A whole decode and a decode in pieces, which reach
the system from different depths, did not agree. So every decode runs on a thread of its own,
started for the file, whose stack is in the same state at every read; the pieces come back over
a bounded channel. Tests decode each fixture from eight call depths, whole and in pieces, and
require identical bits.

**The id and the cache.** The system decoder's id is `audiotoolbox-<OS build>` (`26A434`): the
system's decoder changes with the system. `FileDecoder`'s id names both,
`symphonia-0.6.1+audiotoolbox-26A434`, and is the analysis cache key's decoder part (ADR 0009),
so an OS update re-analyses the library once. That is cheap: the beat model's stored output is
keyed by the decoder of the file (`model_key`: unchanged for files symphonia reads, the system
decoder's id appended for the rest), so only files the system decodes run the model again; the
rest reuse it (51 fixtures re-analysed in 17 s with nine workers under load, against about
115 s from nothing). A per-file key would avoid even that, at the cost of a per-file cache key
in the library; not worth it now.

**Protected files are refused before any decoder reads them.** A `.m4p` by its name; an MP4 by
its own bytes: the type of each audio sample description under
`moov/trak/mdia/minf/stbl/stsd` (`drms`, FairPlay; `enca`, Common Encryption). The error is
`DecodeError::Protected`, "protected by DRM; cannot be played", stored as the track's failure
reason at once, without retries; the track is never offered to the planner. Nothing tries to
remove or work around protection.

**Fixtures.** `scripts/make-m4a-fixtures` encodes the MP3 fixtures' source with `afconvert`
(AAC-LC 128 kbps, HE-AAC 48 kbps, ALAC mono) into `fixtures/m4a/` (1.6 MB). The M1 acceptance
checks pass on all three (beats within 0.33 ms of truth with the DSP tracker); every one decodes
to the source's exact length. The protected cases are made in the tests from these files.

## Consequences

- The encoder's own phase: AAC-LC and HE-AAC decode 5 frames (0.1 ms) ahead of the ALAC decode of
  the same source (cross-correlation), after trimming; harmless, and the beats agree.
- Window decoding (PF-04) has not been built; when it is, through this decoder it reads from a
  seek on the same thread design, and a test must hold a window to the whole decode.
- An HE-AAC file is played at its full output rate (44.1 kHz for the fixture), not the core
  layer's.
- Each decode starts a short-lived thread; decoding is never on a real-time thread, so this is
  allowed by AGENTS.md's rules.
- Supersedes ADR 0009's backlog item; ADR 0009's other decisions stand.
