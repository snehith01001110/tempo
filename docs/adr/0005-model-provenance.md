# ADR 0005: Model files, provenance and selection

Status: Accepted (2026-11-30); amended by 0024 (a second manifest for research-only files)

## Context

Upstream Beat This! (CPJKU) publishes PyTorch checkpoints only. ONNX conversions exist in the
beat-this crate's repository (danigb/beat-this-rs, MIT): a log-mel front end and the `small1`
checkpoint committed to git, and the `final0` checkpoint as a release asset. Release assets can
be replaced, and raw files on a branch can change.

A smoke test on synthetic fixtures (2026-11-30, full model) showed:

- beats quantized to 20 ms frames;
- a mean signed error per fixture between −4 and +24 ms, which depends on the drum sound
  (8.3 ms on a sharp kick, 24.2 ms on a soft kick with an identical grid);
- downbeat phase correct where the music has a backbeat and chord changes, random in kick-only
  passages, and evenly spread on a kick-only track;
- no beats in a beatless intro;
- spurious beats 0.5 to 1 s away near the edges.

## Decision

- `models/MANIFEST.toml` pins every file by SHA-256 and size. Raw URLs name a full commit hash;
  the release asset is pinned by hash alone. Each entry records source, license, upstream
  checkpoint, converter, retrieval date and the upstream training-data statement.
- `scripts/fetch-models` downloads into a `.part` file and installs only on a hash and size
  match. dj-analysis embeds the manifest and re-verifies each file before loading it.
- Selection (`analysis.beat_tracker = "auto"`): the full model if present and verified, else
  the small model, else the DSP tracker. CI uses the small set. The analysis record stores
  which tracker actually ran (with a hash prefix), so results from different models are never
  confused.
- Model output is raw input to refinement (ADR 0007), never the final grid.
- `dj analyze --report` shows full-model and small-model results side by side on real tracks.

## Consequences

- No model is required to build, run or pass the test suite; the DSP fallbacks cover all stages.
- When a model appears or changes, the affected analyses are stale and are redone (ADR 0011).
- Model files stay out of git (83 MB for the full model).
