# dj

An automatic DJ. It analyzes a folder of music files, sequences them into a set, and mixes
them live the way a DJ would, on one Apple Silicon Mac, with an operator console in the browser
(`ui/`).

Status: groundwork done. M0 (skeleton), M1 (analysis), M2 (offline engine), M3 (planner) and
M4 (live playback) pass their acceptance tests; M5 (API, persistence, metrics) and M6 (stem
interfaces, exercised with synthetic stems; no separator ships) are done. M7 (UI groundwork:
the operator console with its Now Playing screen) is done. See `docs/architecture.md`.

```sh
cargo test --workspace                         # works with no model files
scripts/fetch-models                           # optional: Beat This! models (verified by hash)
cargo run -p dj-fixtures --release -- fixtures/out   # synthetic test audio with ground truth
cargo run -p dj-cli -- config defaults         # every threshold, with its default
cargo run --release -p dj-cli -- analyze <dir> --report /tmp/report   # analyze a folder
cargo run --release -p dj-cli -- render --timeline t.json out.wav     # render a timeline
cargo run --release -p dj-cli -- render --auto <dir> mix.wav          # plan and mix a folder
cargo run --release -p dj-cli -- play <dir>                           # play live (stdin commands)
cargo run --release -p dj-cli -- serve <dir>                          # play live, steered over HTTP (docs/api.md)
cargo run --release -p dj-cli -- soak <dir> --hours 12                # 12 h of random commands

scripts/console                                # engine + console in the browser; asks for a music folder once
scripts/console --pick                         # choose another folder (--test: synthetic test tracks)
scripts/console --dev                          # edit the UI live (hot reload); --help for more
```

- `AGENTS.md`: commands and working rules.
- `docs/architecture.md`: how it fits together.
- `docs/adr/`: decisions and their reasons.
- `docs/listening-checklist.md`: what a person must check by ear.
- `docs/ui/visual-checklist.md`: what a person must check by eye.
