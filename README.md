# dj

The backend of an automatic DJ. It analyzes a folder of music files, sequences them into a set,
and mixes them live the way a DJ would, on one Apple Silicon Mac. No UI.

Status: M0 (skeleton), M1 (analysis), M2 (offline engine) and M3 (planner) are done; live
playback (M4) is next. See `docs/architecture.md`.

```sh
cargo test --workspace                         # works with no model files
scripts/fetch-models                           # optional: Beat This! models (verified by hash)
cargo run -p dj-fixtures --release -- fixtures/out   # synthetic test audio with ground truth
cargo run -p dj-cli -- config defaults         # every threshold, with its default
cargo run --release -p dj-cli -- analyze <dir> --report /tmp/report   # analyze a folder
cargo run --release -p dj-cli -- render --timeline t.json out.wav     # render a timeline
cargo run --release -p dj-cli -- render --auto <dir> mix.wav          # plan and mix a folder
```

- `AGENTS.md`: commands and working rules.
- `docs/architecture.md`: how it fits together.
- `docs/adr/`: decisions and their reasons.
- `docs/listening-checklist.md`: what a person must check by ear.
