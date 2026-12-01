# dj

The backend of an automatic DJ. It analyzes a folder of music files, sequences them into a set,
and mixes them live the way a DJ would, on one Apple Silicon Mac. No UI.

Status: M0 (skeleton) is done; analysis (M1) is next. See `docs/architecture.md`.

```sh
cargo test --workspace                         # works with no model files
scripts/fetch-models                           # optional: Beat This! models (verified by hash)
cargo run -p dj-fixtures --release -- fixtures/out   # synthetic test audio with ground truth
cargo run -p dj-cli -- config defaults         # every threshold, with its default
```

- `AGENTS.md`: commands and working rules.
- `docs/architecture.md`: how it fits together.
- `docs/adr/`: decisions and their reasons.
- `docs/listening-checklist.md`: what a person must check by ear.
