# ADR 0009: Decoder abstraction

Status: Accepted (2026-11-30); amended by ADR 0039 (AAC and ALAC through AudioToolbox, no AAC
decoder compiled into the sellable build, protected files refused)

## Context

Beat times are only valid against the exact PCM they were measured on. A decoder that trims
encoder delay differently in playback than in analysis would shift every beat. Store-bought
tracks are often `.m4a` (AAC, sometimes HE-AAC, or ALAC). symphonia decodes AAC-LC only, without
gapless trimming, and its only HE-AAC adapter wraps libfdk-aac, whose license is not allowed.

## Decision

- Decoding sits behind the `Decoder` trait in dj-core. The analysis worker and the engine's
  loader threads use the same implementation, so they always see identical PCM.
- `Decoder::id()` (name and version) is part of the analysis provenance and cache key. Changing
  the decoder re-analyzes.
- M1 ships one implementation on symphonia 0.6 with `mp3`, `aac`, `alac`, `flac`, `wav` and
  `pcm`, and gapless trimming on.
- Untrimmed priming delay (AAC, MP3 without a LAME tag) is tolerated: it is consistent between
  analysis and playback.

## Consequences

- Backlog, not M1: a macOS AudioToolbox decoder for AAC, HE-AAC and ALAC with gapless trimming.
  It implements the same trait and would get its own decoder id.
- Unsupported files are reported by `dj analyze` and never offered to the planner.
