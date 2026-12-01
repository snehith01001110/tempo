# ADR 0011: Track identity, the analysis cache, tag hints and failures

Status: Accepted (2026-11-30)

## Context

The library must make re-running analysis a no-op, survive renames, and never let a broken file
stop a set.

## Decision

- **Identity:** a track is the BLAKE3 hash of its file bytes (`TrackId`). Duplicate files are
  one track. Editing tags or re-encoding makes a new track.
- **Fast path:** `(path, size, mtime)` is stored. If unchanged, the file is not re-hashed, so a
  re-run over 10,000 tracks touches no audio.
- **Cache key:** an analysis is current when all of these match: content hash, analyzer
  version, analysis-config fingerprint (ADR 0006), decoder id (ADR 0009), and the beat tracker
  that `auto` would choose now (ADR 0005). Anything else is stale and re-queued.
- **Tag hints:** BPM and key from ID3 (`TBPM`, `TKEY`), MP4 (`tmpo`, `com.apple.iTunes:initialkey`)
  and Vorbis comments are stored as hints with their raw text and source. They never override
  analysis. `dj analyze --report` shows where tags and analysis disagree.
- **Permanent failure:** after the configured retries, an analysis is recorded as failed with
  its reason. The track stays playable but only with `PlainCrossfade` (`MixCapability::
  PlainCrossfadeOnly`).

## Consequences

- Analysis jobs live in a SQLite table that the background worker process claims
  transactionally. A worker crash leaves the job to be retried, not lost.
- A failed track never disappears from the set and never blocks the planner.
