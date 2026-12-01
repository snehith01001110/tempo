# Working on this repository

Guidance for anyone, human or coding agent, changing this codebase. Read
`docs/architecture.md` first and the ADRs in `docs/adr/` before changing a decision they record.

## What this is

The backend of an automatic DJ: it analyzes a folder of music, sequences a set, and mixes it
live on one Apple Silicon Mac. Milestones: M0 skeleton, M1 analysis, M2 offline engine,
M3 planner, M4 live playback (groundwork done at M4), M5 API, M6 stem interfaces.

## Commands

| Task | Command |
|---|---|
| Build | `cargo build --workspace` |
| Test (no model files) | `cargo test --workspace` |
| Test with models | `scripts/fetch-models --set small && DJ_MODELS_DIR=$PWD/models cargo test --workspace` |
| Lint (CI runs exactly this) | `cargo fmt --all --check && cargo clippy --workspace --all-targets --all-features -- -D warnings && scripts/check-unsafe` |
| License and advisory audit | `cargo deny check` |
| Fetch all models (full + small) | `scripts/fetch-models` |
| Write fixtures to disk | `cargo run -p dj-fixtures --release -- fixtures/out` |
| Regenerate golden files | `DJ_UPDATE_GOLDEN=1 cargo test -p dj-core -p dj-server`, then review the diff |
| Regenerate MP3 fixtures | `scripts/make-mp3-fixtures` (needs `lame`) |
| Print default config | `cargo run -p dj-cli -- config defaults` |
| Analyze a folder (with report) | `cargo run --release -p dj-cli -- analyze <dir> --db /tmp/lib.sqlite --report /tmp/report` |
| M1 acceptance | `cargo test -p dj-analysis --test acceptance_m1 -- --nocapture` (add models for the model path) |
| Per-fixture analysis metrics | `PROBE_MODE=small cargo test --release -p dj-analysis --test probe_all -- --ignored --nocapture` |
| Render a timeline to WAV | `cargo run --release -p dj-cli -- render --timeline <t.json> <out.wav>` |
| Mix a folder automatically | `cargo run --release -p dj-cli -- render --auto <dir> <out.wav> --set-list set.json` |
| Play live (silent virtual device) | `cargo run --release -p dj-cli -- play <dir> --mock` (drop `--mock` for the sound card) |
| Serve the API (silent device) | `cargo run --release -p dj-cli -- serve <dir> --mock` then `curl localhost:7878/v1/status` |
| Develop the UI (engine on fixtures, silent device, Vite) | `scripts/dev-ui`, then open `http://localhost:5173/` (state stays in `target/ui-dev`) |
| Serve the API and a built UI | `cargo run --release -p dj-cli -- serve <dir> --ui ui/dist`, then open `http://127.0.0.1:7878/` |
| Soak (12 h of set time, about 7 min) | `cargo run --release -p dj-cli -- soak <dir>` |
| M4 acceptance | `cargo test -p dj-server -p dj-engine && cargo test -p dj-cli --test live_cli` |
| M3 acceptance | `cargo test -p dj-planner && cargo test -p dj-cli --test acceptance_m3 -- --nocapture` |
| M2 acceptance | `cargo test -p dj-engine --test acceptance_m2 -- --nocapture` (speed bound: add `--release`) |

## Rules

**Audio first.** When a decision is not covered by the brief or an ADR, choose what protects
uninterrupted audio first, then determinism, then simplicity, and record it in a new ADR.

**Real-time code** (render thread, device callback): no allocation, locks, syscalls, file I/O,
logging, or dropping heap data. Commands arrive over `rtrb`; retired objects go to a janitor
thread. Real-time code returns no errors: it degrades and counts.

**Errors.** No `unwrap`/`expect` outside tests (clippy enforces it). `thiserror` in libraries,
`anyhow` only at the edges (CLI).

**`unsafe`** only in `dj-dsp` and FFI wrapper modules (`ffi.rs` or `ffi/`), each block with a
`// SAFETY:` comment. `scripts/check-unsafe` and clippy enforce both.

**Thresholds.** Every musical threshold lives in `dj_core::config`, documented, with a default.
Analysis parameters go in `AnalysisConfig` (they key the cache); planner and engine parameters
never do (ADR 0006).

**Docs.** Every public item has a doc comment (`missing_docs` is an error in CI). Transition
templates state their musical intent.

**Determinism.** The planner and analysis are deterministic: same inputs, same outputs.
Golden files (schemas, example timeline, default fingerprint) change only deliberately.

**Fixtures** describe music as it exists. Never change a fixture to make an analyzer pass; fix
the analyzer. `dj-fixtures` shares no code with what it tests and is never a dependency of the
`dj` binary.

**Licensing.** Run `cargo deny check` before adding a crate, and `npm run licenses` (in `ui/`)
before adding an npm package; both use the allow list in `deny.toml` (ADR 0002, 0020). A model
needs an entry in `models/MANIFEST.toml` that covers the license of its weights and the terms of its training
data (ADR 0002, 0005). Banned: Essentia, libKeyFinder, aubio, Rubber Band, madmom models,
allin1, S-KEY weights, HTDemucs weights, libfdk-aac, `ort`.

**No Python at runtime.** Developer scripts are bash. Python tooling, if ever needed, stays
outside the build.

**You cannot hear the output.** Never claim something sounds good. Report measured metrics,
and add anything that needs ears to `docs/listening-checklist.md`.

**Commits** are small with one concern each. Keep `main` green: fmt, clippy, tests and
cargo-deny pass before every commit.

## Layout

```
crates/dj-core      domain types, config, Timeline contract, Decoder trait (no I/O)
crates/dj-dsp       real-time DSP, TimeStretcher trait
crates/dj-analysis  analysis pipeline, analyzer traits, model manifest
crates/dj-library   SQLite library, content hashing, analysis cache, job table
crates/dj-planner   selection, transitions, requests, compilation to Timeline
crates/dj-engine    decks, mixer, timeline executor, offline and live output
crates/dj-server    session state, command log, persistence, API (M5)
crates/dj-cli       the `dj` binary
crates/dj-fixtures  synthetic fixtures with ground truth (test support only)
config/             generated default configuration
schemas/            generated JSON schemas and example timeline
models/             MANIFEST.toml (model files are fetched, not committed)
fixtures/mp3/       small committed MP3 fixtures
scripts/            fetch-models, make-mp3-fixtures, check-unsafe
docs/               architecture, ADRs, listening checklist, backlog
```
