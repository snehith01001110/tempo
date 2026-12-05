# Working on this repository

Guidance for anyone, human or coding agent, changing this codebase. Read
`docs/architecture.md` first and the ADRs in `docs/adr/` before changing a decision they record.

## What this is

An automatic DJ: it analyzes a folder of music, sequences a set, and mixes it live on one
Apple Silicon Mac, steered from a browser console in `ui/`. Milestones: M0 skeleton,
M1 analysis, M2 offline engine, M3 planner, M4 live playback (groundwork done at M4), M5 API,
M6 stem interfaces, M7 UI groundwork, M8 transitions and skip (`docs/transitions/plan.md`),
M9 the feedback loop and the host UI (`docs/host/plan.md`), M10 the show, transitions,
performance and a sellable build (`docs/m10/plan.md`; done with a "Not met" list in
`docs/acceptance/m10.md`; the owner's hand-over is `docs/m10/handover.md`).

## Commands

| Task | Command |
|---|---|
| Build | `cargo build --workspace` |
| Test (no model files) | `cargo test --workspace` |
| Test with models | `scripts/fetch-models --set small && DJ_MODELS_DIR=$PWD/models cargo test --workspace` |
| Lint (CI runs exactly this) | `cargo fmt --all --check && cargo clippy --workspace --all-targets --all-features -- -D warnings && scripts/check-unsafe` |
| License and advisory audit | `cargo deny check` |
| Fetch all models (full + small) | `scripts/fetch-models` |
| Fetch the research-only weights (personal build only, ADR 0024) | `scripts/fetch-models --set research` |
| The personal build (research-only models allowed) | `cargo build --release -p dj-cli --features research-models`; `scripts/console --research`; as an app, `scripts/app --personal` |
| Split files into stems (personal build; config with `analysis.stems.allow_research_models = true`) | `target/release/dj separate <files> --out target/stems --config <research.toml>` (`--raw` also writes float stems) |
| Separation budget (personal build) | `target/release/dj bench separation --set <perf set> --out target/bench` |
| htdemucs on a fixture, two runs identical (personal build, weights fetched) | `cargo test --release -p dj-analysis --features research-models --test htdemucs` |
| Write fixtures to disk | `cargo run -p dj-fixtures --release -- fixtures/out` |
| Regenerate golden files | `DJ_UPDATE_GOLDEN=1 cargo test -p dj-core -p dj-server`, then review the diff |
| Regenerate third-party notices (after a dependency, UI package, `notices/hand-kept.toml` or model manifest change) | `npm run notices` in `ui/` if a UI package changed, then `DJ_UPDATE_GOLDEN=1 cargo test -p dj-cli --test notices`; `dj licenses` prints them |
| Regenerate MP3 fixtures | `scripts/make-mp3-fixtures` (needs `lame`) |
| Print default config | `cargo run -p dj-cli -- config defaults` |
| Analyze a folder (with report) | `cargo run --release -p dj-cli -- analyze <dir> --db /tmp/lib.sqlite --report /tmp/report` |
| M1 acceptance | `cargo test -p dj-analysis --test acceptance_m1 -- --nocapture` (add `DJ_MODELS_DIR=$PWD/models` for the model paths; the full-model song record needs `scripts/fetch-models`) |
| Per-fixture analysis metrics | `PROBE_MODE=small cargo test --release -p dj-analysis --test probe_all -- --ignored --nocapture` |
| Render a timeline to WAV | `cargo run --release -p dj-cli -- render --timeline <t.json> <out.wav>` |
| M8 acceptance (transition scorecard on fixture sets) | `cargo test --release -p dj-cli --test acceptance_m8 -- --nocapture` (add `DJ_MODELS_DIR=$PWD/models` for the small-model record) |
| Audit real music by the M10 protocol (aggregate only is recorded) | `scripts/eval-real --label <name>` (seeds 1 to 5; music from `DJ_EVAL_MUSIC` or `~/.config/dj/eval-music`; `--compare target/eval/<older run>` prints before and after) |
| The same at the three styles, both builds (TX-10, TX-13) | `scripts/eval-real --label <name>-s0 --style=0`, likewise `--style=0.5` and `--style=1` (extra arguments go to `dj audit`; write `--style=0`, not `--style 0`, which the script reads as a seed list; independent runs can go at once). The personal build's runs plan with stems stored first by the personal build (`target/release/dj separate --library <music dir> --db target/eval/home/library.sqlite --config <research.toml>`) and add `--config <research.toml>` |
| The listening pack: best, median and worst clip per family and link, before and after (names songs: stays under `target/`) | `scripts/listening-pack --after default=target/eval/<run> --after personal=target/eval/<run> [--before baseline=target/eval/<older run> --db target/eval/home/library.sqlite]`, then open `target/listening/<date>/index.html` |
| Audit transitions (scorecard, report, clips) | `cargo run --release -p dj-cli -- audit <dir> --out target/eval/<name>` (`--seed N` for another set; open `report.html`) |
| Feedback report (approval, reasons, blind spots) from the ratings in a state directory | `cargo run --release -p dj-cli -- feedback report --state-dir <dir> --out target/feedback` (open `report.html`; it names songs, never commit it) |
| Feedback benchmark: replay every rated transition with this build | `scripts/feedback-replay` (ratings from `DJ_FEEDBACK_HOME` or `~/.config/dj/feedback-home`, music as for `eval-real`) |
| Re-record the feedback sample log (after changing records, ratings or signals) | `scripts/record-feedback-sample` |
| Measure played transitions the live process missed | `cargo run --release -p dj-cli -- feedback measure <music dir> --state-dir <dir>` |
| Mix a folder automatically | `cargo run --release -p dj-cli -- render --auto <dir> <out.wav> --set-list set.json` |
| Play live (silent virtual device) | `cargo run --release -p dj-cli -- play <dir> --mock` (drop `--mock` for the sound card) |
| Serve the API (silent device) | `cargo run --release -p dj-cli -- serve <dir> --mock` then `curl -H "Authorization: Bearer <token>" localhost:7878/v1/status` with the token it printed (`--no-token` for none; development only) |
| UI: install, lint and types, unit tests, build (in `ui/`, Node from `ui/.nvmrc`) | `npm ci && npm run check && npm test && npm run build` |
| UI: licences and advisories (in `ui/`) | `npm run licenses && npm run audit` |
| UI: regenerate API types after changing an API type (in `ui/`) | `npm run gen:api` (CI runs `npm run gen:api:check`) |
| UI: end-to-end tests (in `ui/`; needs `target/release/dj`, `fixtures/out`, `npm run build:kit`) | `npx playwright install chromium && npm run e2e` (`AUDIO_CHECK_S=10` for a quicker audio check) |
| UI: re-record status fixtures after changing the status or library types | `scripts/record-ui-fixtures` |
| UI: mock mode (recorded set, no engine) | `cd ui && VITE_MOCK=1 npm run dev` |
| UI: host UI mock-ups (every display scene and the control screen, frozen on recorded data) | `npm run build:kit`, then `npx playwright test e2e/mockups.spec.ts` (screens in `test-results/screens/mockups/`), or open `#/mock` in a kit build |
| UI: the display's frame budget (writes `test-results/perf.json`) | `npx playwright test e2e/perf.spec.ts` (in `ui/`) |
| UI: the show's look book and checks (frozen frames in `test-results/screens/show/`) | `npm run build:kit`, then `npx playwright test e2e/show.spec.ts` (in `ui/`); one frame: `?story=blend&at=72&hold=1#/mock/show` in a kit build |
| The room display | Click "Open display" in the console header, drag the window to the TV, press F (or open `http://127.0.0.1:7878/?token=<token>#/display`) |
| Run the engine with the console (rebuilds what changed, opens the browser) | `scripts/console [music dir]`: without a folder, choose one in the console each time (only `--resume` reuses the last one) (`--test` for synthetic tracks, `--dev` for live UI editing, `--resume`, `--mock`; `--help` for all). State stays in `target/console` unless `--real` |
| Serve the API and a built UI | `cargo run --release -p dj-cli -- serve <dir> --ui ui/dist`, then open the `UI on` address it prints (it carries the API token) |
| Build the app (sellable configuration, ad-hoc signed; `target/app/dj.app`) | `scripts/app` (`--licence-check` for the licence check, RL-08) |
| The app's end-to-end check (native panel, a transition, clean quit, the licence; opens windows) | `scripts/app-check` (`--licence-only` for the licence part alone) |
| Build the personal app (research-only models, the Beat This! weights; ad hoc only, never distributed; `target/app/dj Personal.app`) | `scripts/app --personal`, then `DJ_HOME=$PWD/target/app-home-personal open -n "target/app/dj Personal.app"` |
| The personal app's end-to-end check (also: analysed with the beat model, refused by the release wall) | `scripts/app-check --personal` |
| Whether a built app may be released (the wall, ADR 0024) | `scripts/release --check <app>` |
| A release: app and disk image; signed and notarized with `DJ_SIGN_IDENTITY` and `DJ_NOTARY_PROFILE` | `scripts/release` |
| The update check (build 1 updates itself to build 2 with a throwaway key) | `scripts/update-check` |
| The sellable build proves itself (bundle checks and their self-test, deny, licences, perf, fixture gates, real-set aggregate; RL-11) | `scripts/release --dry-run` (`--ci` for steps 1 to 6) |
| Check one app bundle is the sellable build (`--self-test` breaks each condition in a copy) | `scripts/release-check <app>` |
| Soak (12 h of set time, about 7 min) | `cargo run --release -p dj-cli -- soak <dir>` |
| Performance against the M10 budgets (all parts, one table, under 15 min) | `scripts/perf --label <name>` (results in `target/perf/<date>-<name>/`) |
| One part of the bench | `scripts/perf-set target/perf/set`, then `DJ_HOME=$PWD/target/perf/home cargo run --release -p dj-cli -- bench <playback\|analysis\|startup\|scale\|engine> --set target/perf/set --out target/perf/<label> --check` |
| Long fixtures (more bars, no seams) or a stop of silence | `cargo run --release -p dj-fixtures -- <dir> --length 240 [--stop 120:0.3] [--only <name>]` |
| M7 acceptance | `cargo test -p dj-server && cargo test -p dj-cli --test live_cli`, then in `ui/`: `npm test && npm run e2e` |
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

**The show** (ADR 0030, 0031). One screen: the show carries the controls, which appear on
input and fade. The clean display route (`#/display`) never shows a control, a rating or an
error other than a lost connection. The scene description, its projection and the renderers
are pure functions of data and an output time; keep them so (frozen frames, mock-ups and tests
depend on it). Nothing moves for decoration; the only beat pulse is the now line's, within
ADR 0031's limits. One dark theme. One colour means one kind of sound everywhere; numbers have
units, tabular digits and "—" when unknown.

**Feedback data and real music stay home.** `transitions.jsonl`, `feedback.jsonl`,
`signals.jsonl`, feedback reports, replay clips, `scripts/eval-real`'s per-seed reports and the
listening pack name the owner's music: they stay in the state directory or under `target/`.
Only aggregates are committed. The music folder is read only, and its path, or any file,
artist or album name from it, never goes into the repository or a commit message. The
committed sample (`crates/dj-cli/tests/data/feedback-sample/`) is synthetic fixture songs only.

**Feedback benchmark.** A change to `dj-planner` (templates, prediction, compile, sequence)
is committed with the benchmark's aggregate before and after (`scripts/feedback-replay`) in
its message or in the milestone's acceptance record, when a feedback log is available
(`DJ_FEEDBACK_HOME`, like `DJ_EVAL_MUSIC`, is never a default in the repository; a file
under `~/.config/dj/` on the owner's Mac may name them: `feedback-home`, `eval-music`). Bump
`dj_planner::PLANNER_VERSION` when what is played changes.

**Fixtures** describe music as it exists. Never change a fixture to make an analyzer pass; fix
the analyzer. `dj-fixtures` shares no code with what it tests and is never a dependency of the
`dj` binary.

**Licensing.** Run `cargo deny check` before adding a crate, and `npm run licenses` (in `ui/`)
before adding an npm package; both use the allow list in `deny.toml` (ADR 0002, 0020). A model
needs an entry in `models/MANIFEST.toml` that covers the license of its weights and the terms of its training
data (ADR 0002, 0005). Banned: Essentia, libKeyFinder, aubio, Rubber Band, madmom models,
allin1, S-KEY weights, libfdk-aac, `ort`. Research-only weights (HTDemucs, SCNet and any other
trained on restricted data) are banned from anything distributable: they are listed only in
`models/MANIFEST.research.toml` and compiled in only behind the `research-models` feature,
which no distributed build has, and run only with `analysis.stems.allow_research_models` on
(ADR 0024). Never commit, upload or mirror their weights. The sellable build has no AAC
decoder of its own (AAC and ALAC go through AudioToolbox, ADR 0039), no letter key codes and
no "Camelot" in anything that ships, and the product's name in one place
(`dj_core::PRODUCT_NAME`, `ui/src/product.ts`; ADR 0041). `scripts/release-check` proves all of it on a bundle; its
`--self-test` must catch every condition broken (ADR 0048), and CI runs
`scripts/release --dry-run --ci` on every push.

**No Python at runtime.** Developer scripts in `scripts/` are bash. The UI's own tooling
under `ui/scripts/` is Node (ADR 0018). Python tooling, if ever needed, stays outside the build.

**Generated files change only through their generator.** `schemas/*.json`,
`config/defaults.toml`, `ui/src/api/types.gen.ts`, `ui/src/test/fixtures/`, `THIRD-PARTY-NOTICES`
and `ui/third-party-notices.txt` are written by
the commands above; never edit them by hand.

**You cannot hear the output.** Never claim something sounds good. Report measured metrics,
and add anything that needs ears to `docs/listening-checklist.md`.

**You cannot see the UI either.** Never claim it looks good. Attach screenshots (the
end-to-end tests write them to `ui/test-results/screens/`), and add anything that needs eyes
to `docs/ui/visual-checklist.md`.

**Running `dj` during development** (scripts, tests, manual checks): set `DJ_HOME` to a
directory under `target/` and pass `--models` an empty directory. Defaults write the library,
`session.json` and `commands.jsonl` into `~/Library/Application Support/dj`, the operator's
real data. `dj serve` needs its API token (`DJ_API_TOKEN`, or the one it prints;
`--no-token` in tests only; RL-05). Analysis workers end with the process that started them
(ADR 0055); if a killed run leaves `dj analyze-worker` processes behind, that is a bug.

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
crates/dj-server    session state, command log, persistence, API (M5), API schema, UI serving (M7)
crates/dj-audit     transition audit: meters, scorecard, report (ADR 0022)
crates/dj-licence   the licence file and trial, compiled in only with `licence-check` (ADR 0040)
crates/dj-licence-sign  the owner's tool that writes licence files; never bundled
crates/dj-cli       the `dj` binary
crates/dj-fixtures  synthetic fixtures with ground truth (test support only)
config/             generated default configuration
schemas/            generated JSON schemas (config, timeline, API) and example timeline
models/             MANIFEST.toml, MANIFEST.research.toml (personal build only, ADR 0024);
                    model files are fetched, not committed
fixtures/mp3/, m4a/ small committed MP3 and M4A fixtures (`fixtures/out/` is written, not committed)
notices/            hand-kept notices and licence texts for THIRD-PARTY-NOTICES (RL-03)
site/               the starter website (RL-10): one page, no third-party resource
scripts/            developer scripts (bash): models, fixtures, console, eval-real, listening-pack,
                    feedback-replay, perf, app, app-check, release, release-check, update-check
app/                the macOS app's Swift shell (ADR 0040): Sources/, Info.plist, entitlements,
                    probes/ (the first proofs), test/ (the update check's throwaway key tool)
ui/                 the console, which is the show, and the room display: React + TypeScript on
                    Vite (ADR 0018, 0030, 0031), not a crate: src/show (scene, projection,
                    WebGL2 and Canvas 2D renderers, governor, controls, inspector), src/screens
                    (library, set log, health, now), src/control, src/display, src/waveform,
                    src/host (kit, clock, fetching)
docs/               architecture, ADRs, listening and visual checklists, backlog, API
docs/release/       drafts for counsel (EULA, privacy, terms, questions), licensing, updates,
                    the model mirror, stem vendors, first launch, music sources
docs/m10/           the M10 plan, its ticket files (GW, PF, AN, ST, EN, TX, SH, RL, FIN) and the
                    owner's hand-over (`handover.md`)
```
