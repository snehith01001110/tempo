# ADR 0006: Configuration split and the analysis cache key

Status: Accepted (2026-11-30); amended by 0024 (`analysis.stems` is not in the fingerprint)

## Context

All thresholds live in one versioned configuration type. Analysis results are cached. If the
whole configuration keyed the cache, changing a planner threshold would re-analyze 10,000
tracks.

## Decision

`Config` has three sections: `analysis`, `planner`, `engine`. Only `AnalysisConfig` is
fingerprinted (BLAKE3 over its canonical JSON) into the analysis cache key. Planner and engine
parameters are never part of it.

- Every field has a documented default; a config file only states overrides.
- Unknown keys are errors, so a typo cannot silently become a default.
- Validation names the offending field (`planner.tempo.sync_freely_max`).
- `config_version` must match the build. Adding a field with a default needs no bump;
  renaming, removing or changing a field's meaning does.
- Generated artifacts are committed and kept current by tests: `schemas/config.schema.json`
  (with descriptions and defaults), `config/defaults.toml`, and the default analysis fingerprint.

## Consequences

- Tests prove that planner and engine changes leave the fingerprint unchanged and that analysis
  changes move it.
- The default fingerprint is a golden value. Changing it invalidates every cached analysis, so
  it is updated deliberately (`DJ_UPDATE_GOLDEN=1`), never casually.
