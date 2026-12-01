# ADR 0001: Technology stack

Status: Accepted (2026-11-30)

## Context

The build brief fixes the stack: Rust in one Cargo workspace and one binary, no Python at
runtime, no garbage collection on the audio path. It asks for every crate's license and current
API to be verified before use. That verification was done on 2026-11-30 (Rust 1.94.1,
macOS 27 on Apple Silicon) by building the whole stack in a scratch project and auditing it with
cargo-deny.

## Decision

| Concern | Crate | Version | License | Notes from verification |
|---|---|---|---|---|
| Audio output | cpal | 0.18.2 | Apache-2.0 | Device loss arrives as `ErrorKind::DeviceNotAvailable`; CoreAudio xruns are reported as `ErrorKind::Xrun`; default-device reroutes as `DeviceChanged`. |
| Decoding | symphonia | 0.6.1 | MPL-2.0 | Gapless is `AudioDecoderOptions::gapless`, on by default. `mp3`, `aac`, `alac` are not default features. AAC is AAC-LC only and not gapless; HE-AAC is unsupported (see ADR 0009). |
| Resampling | rubato | 5.1.0 | MIT OR Apache-2.0 | New `audioadapter`-based API. |
| SPSC queues | rtrb | 0.4.1 | MIT OR Apache-2.0 | `RingBuffer::new(n)` returns producer and consumer, as before. |
| Time-stretch | signalsmith-stretch | 0.1.3 | MIT (C++ library MIT) | `process(input, output)` sets the ratio by block lengths; `input_latency()`, `output_latency()`, `seek()`, semitone transpose. Builds C++ via `cc` and `bindgen`, so libclang is needed at build time (Xcode provides it). |
| Loudness | ebur128 | 0.1.11 | MIT | |
| ML inference | rten (through beat-this) | 0.24 | MIT OR Apache-2.0 | See ADR 0003. |
| Beat/downbeat model | beat-this | 1.1.0 | MIT | Pure-Rust rten backend by default. See ADR 0005. |
| Key model | none | | | S-KEY weights are non-commercial. See ADR 0004. |
| Library store | rusqlite (bundled) | 0.43.0 | MIT (SQLite public domain) | |
| API (M5) | axum, tokio | 0.8.9, 1.54.1 | MIT | |
| Errors, logging | thiserror, anyhow, tracing | 2.0.21, 1.0.105, 0.1.44 | MIT/Apache | |
| Config, schemas | serde, serde_json, toml, schemars | 1.0.229, 1.0.154, 1.2.3, 1.2.3 | MIT/Apache | `serde_json` with `float_roundtrip` for exact Timeline round trips. |
| Hashing | blake3 | 1.8.9 | CC0-1.0 OR Apache-2.0 | Content hashes and config fingerprints. |
| Tests | proptest, criterion, assert_no_alloc | 1.12.0, 0.8.2, 1.1.2 | MIT/Apache; BSD-1-Clause | Render-loop allocation check for Rust code (see below). |
| WAV I/O | hound | 3.5.1 | Apache-2.0 | Fixtures and offline render output. |

Swappable components sit behind traits in the crate that owns them: `Decoder` (dj-core),
`BeatTracker`, `KeyDetector`, `StructureAnalyzer`, `StemSeparator` (dj-analysis),
`TimeStretcher` (dj-dsp), `AudioOutput` (dj-engine).

The workspace adds one crate to the brief's list: `dj-fixtures`, a test-support crate that
generates synthetic audio. It is never a dependency of the `dj` binary.

The toolchain is pinned in `rust-toolchain.toml` (1.94.1, edition 2024).

## Consequences

- beat-this pins `rten 0.24` and `rubato 3`, so the lock file carries two versions of each
  (accepted; cargo-deny reports duplicates as warnings).
- `assert_no_alloc` only sees Rust's global allocator, not C/C++ `malloc`/`new` (Signalsmith,
  CoreAudio). M2 result: a `malloc_logger` hook counted nothing, not even a Rust `Vec`, so it
  cannot replace `assert_no_alloc`, which stays for Rust code (a canary check confirmed it
  counts allocations). For Signalsmith, which is C++, a dj-dsp test reads the malloc zone's
  bytes in use around 2,000 `process()` calls: unchanged (1,022,512 bytes before and after). The
  only allocation in `process()` is the growth of its `peaks` vector, which a noise warm-up at
  construction pre-sizes (ADR 0013).
- Versions move. Re-verify license and API before bumping any crate in the table.
