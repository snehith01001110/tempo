# ADR 0003: Inference runtime

Status: Accepted (2026-11-30); amended by 0024 (a separator may use rten directly)

## Context

The brief allows `ort` (ONNX Runtime, CoreML execution provider) or `rten`. On 2026-11-30, `ort`
is still a release candidate (2.0.0-rc.15), and the beat-this crate uses it only with
`load-dynamic`, which needs a `libonnxruntime` dylib at runtime. `rten` is pure Rust and is
beat-this's default backend. With S-KEY excluded (ADR 0004), Beat This! is the only model.

## Decision

Run inference on rten through the beat-this crate (`default-features = false`). Do not depend
on `ort` or `rten` directly. `ort` and `ort-sys` are banned in `deny.toml`.

## Consequences

- One self-contained binary with no dynamic libraries to ship or locate. Builds offline from
  vendored crates.
- CPU only (no CoreML). Measured: the small model analyzes 60 s of audio in about 0.7 s on this
  Mac (roughly 88× real time). Analysis runs in a background process, so this is ample.
- The rten version follows beat-this (0.24 today, alongside newer rten releases). If another
  model is added later, its runtime choice gets its own ADR.
