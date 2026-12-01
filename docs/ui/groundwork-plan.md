# UI groundwork: plan and tickets (M7)

Status: done, 2026-12-01. All 19 tickets are built; the record is `docs/acceptance/m7.md`,
which also lists what differs from this plan. `scripts/dev-ui` (UI-16) has since become
`scripts/console --dev`.
Written against GitHub `main` at `b6ea0e0` (M0 to M6 done).
Checked against the source twice: while writing, and by an independent review whose 17
findings are folded in.

"Groundwork" means the same thing it meant for the engine: the layout, toolchain, contract,
test harness and one thin screen that proves every layer end to end. Feature screens come after.

## One repository

Keep one repository. Put the UI in `ui/` at the root.

Reasons that are specific to this codebase:

1. **The contract is Rust types.** `StatusView`, `ApiCommand` and `Ack` in
   `crates/dj-server` are what the UI consumes. A field or a template name changes on both
   sides in one commit, and a drift check can only run when the schema and the generated
   TypeScript sit in one tree.
2. **The UI is served by the `dj` binary.** The end-to-end test needs `dj` and the built UI
   from the same commit.
3. **ADR 0001 already says one workspace and one binary.** The product is one artifact.
4. **One rule book.** One `AGENTS.md`, one CI, one ADR log. An agent in a worktree sees both
   sides of a change.

What it costs, and how the plan pays for it:

| Cost | Answer |
|---|---|
| A second toolchain (Node) in a Rust-only repo | Pinned version; Node is never needed for `cargo build` or `cargo test` (UI-05, UI-07) |
| cargo-deny cannot see npm packages | Same allowlist enforced for npm (UI-08) |
| CI time | UI checks run in their own job on Linux (UI-09); only the end-to-end job needs macOS |
| Layout | `ui/`, not `crates/ui`: the workspace is `members = ["crates/*"]`, so any folder under `crates/` must be a crate |

Split later only if a guest-facing site is deployed on its own schedule, a separate team owns
it, or one half is published separately. Even then the schema stays the contract.

## Decisions, with defaults

Tickets assume the defaults. UI-01 records them in an ADR; change them there first.

| # | Decision | Default | Why | Whose call |
|---|---|---|---|---|
| D1 | What the UI is | An operator console: a web app served by `dj serve`, opened in a browser on the DJ Mac | `docs/api.md` names its callers as "operator, booth tablet, later a guest". A browser reaches all three; a desktop shell (Tauri, Electron) reaches one | Owner |
| D2 | Framework | React, TypeScript (strict), Vite | Widest tooling; nothing here needs more. Svelte or Solid would also work | Owner |
| D3 | Package manager | npm | Ships with Node. This machine has Node 25.9 and npm 11.12; pnpm and bun are not installed | Either |
| D4 | Styling | CSS custom properties as tokens, CSS Modules | No runtime dependency; fits the repo's habit of few, vetted dependencies | Either |
| D5 | Lint and format | Biome, plus `tsc --noEmit` | One tool instead of ESLint, its plugins and Prettier | Either |
| D6 | State | A small store read through `useSyncExternalStore`; no state library | One WebSocket and a handful of requests | Either |
| D7 | How it is served | Dev: Vite proxies `/v1` to `127.0.0.1:7878`. Production: `dj serve --ui <dir>` on the same origin. No CORS | Same origin both ways, so the server never has to grant cross-origin access | Plan |
| D8 | Contract | `schemas/api.schema.json` as a golden file; TypeScript generated from it | The repo already does this for `config` and `timeline` | Plan |
| D9 | Visual direction | Dark first, large type and touch targets | It sits in a dark booth. Everything beyond that is taste | Owner |
| D10 | Milestone name | M7, acceptance in `docs/acceptance/m7.md` | Continues M0 to M6 | Owner |
| D11 | Where tickets live | This file | The repository is public and has no issues yet; filing 19 public issues is the owner's call | Owner |

Node 25 is an odd-numbered release line, which is never long-term support. UI-07 pins an LTS.

## What reading the backend turned up

Each of these shaped a ticket.

**Repository state**

- Local `main` in the primary checkout still points at the empty initial commit `9312f91`.
  GitHub `main` is at `b6ea0e0` with all of M0 to M6. A workspace cut from local `main`
  starts with no code (this one did).
- CI on `b6ea0e0`: lint and cargo-deny passed; both test jobs were still running when this
  was written. The five runs before it were cancelled by newer pushes, so no test run had
  completed on the tip yet.
- `main` is not protected and has no required checks.

**The API is not yet enough for a screen**

- **Nothing lists tracks.** Commands take a track id or name (`resolve()` in
  `crates/dj-cli/src/play.rs`), but a client has no way to learn either. No UI can offer a
  request. → UI-04
- **No position in the track.** `StatusView` has the set clock `now_s` only. A progress bar
  needs position and duration. → UI-03
- **Requests are invisible.** The forced queue and `play_soon` deadlines are in
  `session.json` only. → UI-03
- **A restart looks like a glitch.** Output time and `revision` restart at zero after
  `--resume` (ADR 0016). Nothing in the status says "new process". → UI-03
- **`template` has two spellings.** The API sends the Rust debug name
  (`format!("{template:?}")`, so `BlendBassSwap`); `dj render --set-list` serializes the
  same enum as `blend_bass_swap`. → UI-02
- **The API starts after analysis.** `run_live` calls `tracks()` (scan and analysis) before
  `dj_server::serve`. On a large new library nothing answers for minutes, and a UI served
  by the same process would not load. → deferred, see "After groundwork"
- **`upcoming` is short on purpose.** The session keeps `PLAN_AHEAD = 2` transitions past
  the committed ones and replans on every event. A UI can show "next", not a set list. → UI-17
- **Errors are plain text.** `400`, `422` and `503` have text bodies; a refusal is a `200`
  with `accepted: false`. → UI-11
- **Silence on the WebSocket is ambiguous.** The server sends no pings and re-sends nothing
  that is unchanged (`stream_status`, `ControlLink::publish`). The status also freezes when
  the output device stalls, because `rendered` advances only while the ring has room
  (`Renderer::pump`). A client cannot tell a dead connection from a stalled engine.
  → UI-03 adds a heartbeat, UI-12 uses it

**Things that would bite during the build**

- **CI runs `--all-features` everywhere** (clippy, tests, rustdoc; cargo-deny has
  `all-features = true`). Gating an embedded UI behind a cargo feature would make a UI build
  a prerequisite of every Rust job. → UI-05 takes a directory at run time instead
- **Default state lives in `~/Library/Application Support/dj`**: the library database,
  `session.json` and `commands.jsonl`. A development run with defaults overwrites the real
  saved session and adds fixture tracks to the real library. → the rule in "Before any ticket"
- **A browser becomes a client of an unauthenticated API.** JSON-only `POST` already forces
  a CORS preflight the server never grants. WebSockets are exempt from CORS, and DNS
  rebinding makes a hostile page same-origin. → UI-06
- **The browser shares a Mac with the real-time engine.** "Audio first" applies to the UI
  too, and it has to be measured, not assumed. → UI-18
- **`AGENTS.md` says developer scripts are bash.** The UI's own tooling (type generation,
  the licence check, the status recorder) is Node. → UI-01 decides, UI-19 amends the rule
- **README and `docs/architecture.md` both say "No UI."** → UI-19
- **Rust rules apply to every server ticket:** doc comments on every public item
  (`missing_docs` fails CI), no `unwrap`/`expect` outside tests, `cargo deny check` before
  adding a crate, an ADR for any decision the brief does not cover.

## Target shape

```
crates/…            unchanged, plus API additions in dj-server, dj-planner and dj-cli
schemas/api.schema.json   generated from the Rust API types, golden-checked
ui/
  package.json, package-lock.json, .nvmrc, vite.config.ts, biome.json, tsconfig.json
  src/api/          types.gen.ts (generated), client.ts, status store
  src/design/       tokens.css, primitives
  src/screens/      now/  (library/ and health/ are placeholders)
  src/test/         recorded status fixtures, fake WebSocket
  e2e/              Playwright
scripts/dev-ui      one command: engine on fixtures with a silent device, plus Vite
docs/ui/            this plan, visual checklist
```

- **Developing:** `scripts/dev-ui`, then the Vite URL. Vite proxies `/v1` (HTTP and
  WebSocket) to the engine.
- **Running a set:** `npm run build` once, then `dj serve <music> --ui ui/dist` and open
  `http://127.0.0.1:7878/`.
- **Building the engine:** unchanged. `cargo build` and `cargo test --workspace` never
  need Node.

## Order of work

UI-01 goes first: both lanes record decisions in its ADR.

- **Rust lane**, one agent, strictly in order because every ticket edits `api.rs` and
  `play.rs`: UI-02 → UI-03 → UI-04 → UI-05 → UI-06.
- **Frontend lane:** UI-07 → UI-08 → UI-09, with UI-13 and UI-16 alongside. Then UI-10,
  once UI-04 has landed. Then UI-11, UI-12 and UI-14 in parallel. Then UI-15 → UI-17 →
  UI-18 → UI-19.

| Ticket | Needs |
|---|---|
| UI-01 | nothing |
| UI-02 | UI-01 |
| UI-03 | UI-02 |
| UI-04 | UI-03 |
| UI-05 | UI-04 |
| UI-06 | UI-05 |
| UI-07 | UI-01 |
| UI-08 | UI-07 |
| UI-09 | UI-08 |
| UI-10 | UI-04, UI-09 |
| UI-11 | UI-10 |
| UI-12 | UI-10 |
| UI-13 | UI-07 |
| UI-14 | UI-10 |
| UI-15 | UI-11, UI-12, UI-13, UI-14 |
| UI-16 | UI-07 |
| UI-17 | UI-15, UI-16 |
| UI-18 | UI-05, UI-17 |
| UI-19 | everything |

Critical path: UI-01 → UI-02 → UI-03 → UI-04 → UI-10 → UI-12 → UI-15 → UI-17 → UI-18.
UI-05 is off that path but must land before UI-18.

Two agents can work at once, one per lane. While the Rust lane lands the contract
(UI-02 to UI-04), the frontend lane does UI-07, UI-08, UI-09, UI-13 and UI-16, none of
which need it.

Files several tickets edit. Do not run two of these tickets at the same time:

| File | Tickets |
|---|---|
| `crates/dj-server/src/api.rs`, `crates/dj-cli/src/play.rs` | UI-02, 03, 04, 05, 06 |
| `crates/dj-server/src/session.rs` | UI-02, 03 |
| `schemas/api.schema.json`, `ui/src/api/types.gen.ts` | UI-02, 03, 04, 10 |
| `docs/api.md` | UI-02 to UI-06 |
| `docs/adr/README.md` | UI-01, 06, 08 |
| `.github/workflows/ci.yml` | UI-09, 10, 18 |
| `ui/package.json`, `ui/package-lock.json` | UI-07, 08, 10, 13, 14, 18 |
| `ui/vite.config.ts` | UI-07, 13, 14 |
| `scripts/dev-ui` | UI-06, 16 |
| `AGENTS.md` | UI-02, 05, 07, 08, 19 |

On a lockfile conflict, rebase and regenerate with `npm install`; never merge it by hand.

## Before any ticket

- Branch from GitHub `main` at `b6ea0e0` or later, and update local `main` first.
- Wait for the CI run on that commit to finish green.
- **Running `dj` anywhere in this work** (a script, a test, a manual check): set `DJ_HOME`
  to a directory under `target/`, and pass `--models` pointing at an empty directory, as
  `crates/dj-cli/tests/live_cli.rs` does. `DJ_HOME` moves the library database,
  `session.json` and `commands.jsonl` together. The empty model directory keeps results
  independent of which models happen to be installed.

## Tickets

Sizes: S is one small PR, M is one ordinary PR, L is a PR with real unknowns.

### Contract and server (Rust)

#### UI-01 · ADR 0018: the UI lives here; scope, stack, serving · S

**Why.** `AGENTS.md`: a decision the brief does not cover gets an ADR. A second toolchain
and a new deliverable both qualify.

**Do.**
- `docs/adr/0018-ui.md` in the house format, recording D1 to D8 with the reasons above.
- A version-and-licence table for every npm package the scaffold uses, verified on the day,
  like ADR 0001's. UI-07 fills it in.
- State that Node is a build-time tool: the `dj` binary gains no JavaScript runtime.
- State that tooling under `ui/` may be Node scripts. Scripts under `scripts/` stay bash.
- Rejected alternatives: a second repository, a desktop shell, a cargo feature for
  embedding, OpenAPI through `utoipa`.
- Add the row to `docs/adr/README.md`.

**Done when.** The owner has confirmed or changed D1, D2, D9, D10 and D11, and the ADR is merged.

#### UI-02 · A schema for the API types · M

**Why.** `config` and `timeline` have generated, golden-checked schemas. The API has none,
and the UI's types should come from one.

**Do.**
- Add `schemars` to `dj-server`. Derive `JsonSchema` on `ApiCommand`, `ApiKind`,
  `StatusView`, `TrackView`, `TransitionView`, `MetricsView` in `api.rs`, and on `Ack` in
  `session.rs`.
- Change `TransitionView.template` from `String` to `TemplateKind`, so the API sends
  `blend_bass_swap`. Drop `Default` from `TransitionView`: `TemplateKind` has none, and
  nothing uses the default. This breaks `/v1/status` for existing clients; there are none.
- A golden test in `dj-server` writes `schemas/api.schema.json`, one document with a
  definition per wire type. `dj-core/src/golden.rs` is `pub(crate)` and its message names
  `-p dj-core`; copy its 20 lines rather than widen `dj-core`.
- `ApiCommand` flattens an internally tagged enum (`#[serde(flatten)] kind`). The reviewer
  read `schemars` 1.2.3's flatten code and expects it to work; confirm the schema comes out
  as alternatives discriminated on `kind` before building on it.
- Update `docs/api.md` (its example shows `"template": "BlendBassSwap"`) and the golden
  command in `AGENTS.md`.

**Done when.** `cargo test --workspace` passes; the golden file is committed; a test parses
the curl example from `docs/api.md` into `ApiCommand`.

**Depends on.** UI-01.

#### UI-03 · Status carries what a screen needs · M

**Why.** Four gaps from the review: no track position, no pending requests, no way to tell
a restart, and silence that could mean two things.

**Do.**
- **`session_id`:** a string unique to the process (start time and pid are enough; no new
  crate). Pass it to `dj_server::serve`, which seeds the initial status with it. The watch
  channel starts from `StatusView::default()` and serves that until the first publish; an
  empty id followed by the real one would look like a restart. `Session` itself stays free
  of wall clocks.
- **`playing.position_s` and `playing.duration_s`,** both nullable. Compute the position on
  the clip of the track `status()` calls current. It cannot simply reuse
  `Session::snapshot`: `status()` makes the incoming track current as soon as its
  transition starts (`start_s <= now + 0.5 s`), and `start_s` can come before that track's
  audio (a tempo ramp, an echo build). In that window the position is null.
- **Message rate.** `now_s` is rounded to 0.1 s and unchanged statuses are not re-sent, so
  clients get about 10 messages a second. Compute the position at the rounded `now_s`.
  Rounding the two separately makes them change on different ticks and doubles the rate.
- **`TrackView`** gains optional `title` and `artist` from the tags. `name` stays the file
  stem.
- **`requests`:** the tracks someone asked for, each with its remaining `within` (null for
  `play_next`). The forced queue cannot be published as is: it also holds bridge tracks the
  planner routed in (`self.queue.extend(route)`), and deadlines are absolute play-order
  indices. `Session` has to record which entries were requested, and convert deadlines the
  way `snapshot` does.
- **Heartbeat.** `stream_status` re-sends the current status when a second passes with no
  change. Update `docs/api.md`, which says unchanged states are never re-sent.

**Done when.** The golden schema is updated, and tests show:
- position advances, and is null in the window before an incoming track's audio starts;
- `session_id` is already set in the first status a client reads, and differs after `--resume`;
- a `play_soon` appears in `requests` and leaves when its transition is committed; a bridge
  track never appears;
- consecutive ticks inside one 100 ms window publish once;
- a WebSocket client receives a message within 1.5 s while the status is frozen.

**Depends on.** UI-02.

#### UI-04 · `GET /v1/library` · M

**Why.** Nothing lists tracks, so no client can make a request it did not already know the
name of.

**Do.**
- Response: `session_id` and `tracks`, each with `id`, `name`, `title`, `artist`,
  `duration_s`, tempo, key, energy and mix capability.
- Capability is not in the stored analysis: `MixCapability` is "derived by the planner …
  not stored", and `capability()` in `dj-planner/src/track.rs` is `pub(crate)`. Add a
  public way to ask the planner, and read it before the planner moves into `Session`. A
  track whose analysis failed is `plain_crossfade_only`, not null.
- Tempo comes from `grid.tempo`, so it is null for a track without a beat grid as well as
  for a failed one. Key and energy are null only where analysis failed.
- The library is read once at start-up (ADR 0016). Build the list once in `dj-cli` and pass
  it to `dj_server::serve`; the API thread answers from memory with no trip through the
  control loop.
- `serve()` gains a parameter: update `dj-cli` and the `dj-server` tests that call it.
- Add the types to the golden schema and a section to `docs/api.md`.

**Done when.** Tests show every playable track is listed; a track whose analysis failed
appears with null tempo, key and energy and `plain_crossfade_only`; a beatless track has a
null tempo. The doc states the response is not paginated.

**Not here.** Played and queued flags per track (they need history; see "After
groundwork"), search, pagination, sections, waveforms.

**Depends on.** UI-03 (same files, and it reuses `session_id`).

#### UI-05 · `dj serve --ui <dir>` · M

**Why.** One origin for the page and the API in production, without tying the Rust build
to Node.

**Do.**
- An optional flag. Read every file under the directory into memory, with a content type
  by extension, at the top of `run_live`, before analysis. A missing `index.html` then
  fails in the first second, not after minutes of analysis.
- Serve `/` and the assets from memory. Any other `GET` outside `/v1` returns
  `index.html`. An unknown `/v1/…` stays `404`.
- `Cache-Control: no-cache` on `index.html`, long-lived and `immutable` on hashed assets,
  `X-Content-Type-Options: nosniff` on all.
- Without the flag nothing changes.
- No cargo feature, and no new crate expected. If `tower-http` is preferred, run
  `cargo deny check` first and record it in ADR 0018.

**Done when.** Tests against a temporary directory cover: index, an asset with the right
type, the fallback, `/v1/nope` as `404`, a `..` path that cannot leave the directory, and a
missing `index.html` failing before any analysis starts. `docs/api.md` and the `AGENTS.md`
command table are updated.

**Not here.** Embedding the UI in the binary.

**Depends on.** UI-04 (same files).

#### UI-06 · Host and Origin checks · S

**Why.** See "A browser becomes a client" above. This is the cheapest moment to close both
holes; it can slip to "before the first event" but not past it.

**Do.**
- Refuse a request whose `Host` is not the **bound** address, `localhost:<port>` or
  `127.0.0.1:<port>`. The tests listen on port 0 and send the real port, so the check must
  use the address the listener got, not the one it was asked for. `--allow-host` adds names.
- On `POST` and on the WebSocket upgrade, refuse an `Origin` that is present and not
  allowed. A missing `Origin` is a non-browser client such as curl and stays allowed.
- `--allow-origin` adds origins. `scripts/dev-ui` passes the Vite origin, because the
  proxy forwards the page's `Origin`.
- The Vite proxy must present the engine's own `Host` (`changeOrigin: true`, set in UI-07).
  Without it the proxy forwards `localhost:5173` and every development request is refused.
- Record it as `docs/adr/0019-…`, amending 0016's "no authentication" consequence.

**Done when.** A test per case passes; every existing API test and every curl example in
`docs/api.md` still works; `scripts/dev-ui` still gives a live page.

**Not here.** Authentication. Listening beyond loopback still waits for the backlog item
"API authentication and rate limits".

**Depends on.** UI-05 (same files).

### UI foundation

#### UI-07 · Scaffold `ui/` · M

**Do.**
- Vite, React and TypeScript with `strict` and `noUncheckedIndexedAccess`; Biome; Vitest
  with Testing Library; npm with a committed lockfile.
- `.nvmrc` and `engines` pin a Node LTS.
- Scripts: `dev`, `build`, `check` (Biome and `tsc --noEmit`), `test`.
- Vite proxies `/v1` to `http://127.0.0.1:7878` with WebSocket upgrade and
  `changeOrigin: true`.
- `.gitignore` gains `ui/node_modules` and `ui/dist`.
- A placeholder page that fetches `/v1/status` and prints the track name, to prove the proxy.
- No state, router, component or CSS library.

**Done when.** On a clean clone `cd ui && npm ci && npm run check && npm test && npm run
build` passes; with the engine running under the rule in "Before any ticket",
`npm run dev` shows the playing track; the versions and licences are in ADR 0018.

**Depends on.** UI-01.

#### UI-08 · Licence and advisory policy for npm · S

**Why.** ADR 0002 is enforced by cargo-deny, which sees crates only.

**Do.**
- `docs/adr/0020-…`, extending 0002 to npm. Packages that end up in the bundle must be on
  ADR 0002's list exactly. Dev-only packages are checked too, as ADR 0002 does for
  dev-dependencies; each exception is named with its reason.
- `npm run licenses` fails on anything outside the list.
- `npm audit --omit=dev --audit-level=high` for advisories.
- Extend the third-party-notices item in `docs/backlog.md` to cover bundled JavaScript.
- Add npm to the Licensing rule in `AGENTS.md`.

**Done when.** The script passes on the scaffold and fails when a GPL package is added on
purpose (then removed).

**Depends on.** UI-07.

#### UI-09 · CI job for the UI · S

**Do.**
- A `ui` job on `ubuntu-latest`: Node from `.nvmrc` with the npm cache, `npm ci`,
  `npm run check`, `npm test`, `npm run build`, `npm run licenses`.
- Upload `ui/dist` as an artifact for UI-18.
- Leave the Rust jobs alone. No path filters yet: `main` has no required checks, and a
  skipped required check blocks a merge, so the two belong in one later change.

**Done when.** The job is green on a PR, and a lint error introduced on purpose fails it.

**Depends on.** UI-08.

#### UI-10 · TypeScript types generated from the schema · S

**Do.**
- `npm run gen:api` writes `ui/src/api/types.gen.ts` from `schemas/api.schema.json`. The
  file is committed.
- A step in the `ui` job regenerates it and fails on a diff.
- A type-level test: `ApiCommand` narrows on `kind`, and `TransitionView["template"]` is a
  union of string literals.

**Done when.** Changing a Rust API type without regenerating fails CI, either at the Rust
golden test or at this step.

**Depends on.** UI-04, so the types do not change under UI-11 and UI-12; and UI-09, whose
job carries the check.

#### UI-11 · API client · M

**Do.**
- `sendCommand(kind)` fills `caller` (default `operator-ui`), `request_id` and
  `idempotency_key`.
- Generate ids with `crypto.randomUUID()`, falling back to `crypto.getRandomValues()`:
  `randomUUID` exists only on HTTPS and localhost, and a tablet on the LAN is neither.
- A timeout longer than the server's 2 s reply limit.
- On `503` or a network error, retry a bounded number of times with the **same**
  idempotency key.
- `accepted: false` is a normal result carrying `message`, not an exception.
- Text error bodies become a typed error with the status and the text.
- Never retry across a `session_id` change: keys live in server memory and do not survive
  a restart (ADR 0016).
- `getLibrary()`.

**Done when.** Unit tests with a mocked `fetch` cover: accepted, refused, `503` then
success with one key, timeout, a malformed body.

**Depends on.** UI-10.

#### UI-12 · Live status store · M

**Do.**
- One WebSocket to `/v1/events`, its URL derived from `location`.
- A store read through `useSyncExternalStore`, with selector hooks so a component
  re-renders only when its slice changes.
- Reconnect with capped exponential backoff and jitter.
- **Stale:** UI-03's heartbeat sends something every second, so 3 s without a message
  means the connection is gone. Mark it stale and reconnect.
- **Stalled:** messages arrive but `now_s` has not moved for 2 s. The engine is reachable
  and not advancing, which is what a lost output device looks like. Report it as an engine
  fault, not a lost connection, and do not reconnect.
- Connection states: `connecting`, `live`, `stalled`, `stale`, `offline`.
- On a new `session_id`: drop derived state and notify subscribers, so the library is
  fetched again.
- An interpolated clock: `now_s` and `position_s` advance from `performance.now()` between
  messages and re-anchor on each message. It never runs backwards for the same track in the
  same session, stops while stalled, and handles a null position. Animation frames run only
  while the tab is visible.
- Handle `playing: null`, the status before the control loop first publishes.

**Done when.** Unit tests with a fake WebSocket and fake timers cover the reconnect
schedule, stale against stalled, the session reset, a selector that ignores unrelated
changes, and the clock across a track change.

**Depends on.** UI-10.

#### UI-13 · Design tokens and primitives · M

**Do.**
- Tokens as CSS custom properties: colour, spacing, type, radius, motion. Dark theme
  first; a light theme through the same tokens.
- Touch targets of at least 44 px, visible focus, `prefers-reduced-motion` honoured,
  AA contrast.
- Primitives: Button with a pending state, Panel, Stat, Meter, ProgressBar, Badge, Toast,
  Banner.
- Helpers: `clock(seconds)` matching the CLI's `h:mm:ss`; a track label (title and artist,
  else the file name); a countdown.
- A kit page at `/#/kit` showing every primitive in every state. It is included in
  development builds and in builds made with `VITE_KIT=1`, so UI-18 can open it. No
  Storybook.

**Done when.** The kit page renders everything, the helpers have unit tests, and
screenshots of the kit page are attached to the PR. The automated accessibility check runs
in UI-18: contrast cannot be computed outside a real browser.

**Depends on.** UI-07. The look itself is D9, the owner's call.

#### UI-14 · Recorded fixtures and a mock transport · S

**Why.** Screens should be buildable and testable without the engine, and recordings must
not rot.

**Do.**
- A Node script under `ui/` that runs `dj serve --mock` on fixtures (under the rule in
  "Before any ticket"), sends a scripted sequence (a skip, a `play_next`, a `play_soon`, a
  refused request) and records `/v1/events` to `ui/src/test/fixtures/*.jsonl`. Node has a
  WebSocket client built in.
- A unit test checks every recorded message strictly: no key the schema does not define,
  and every key it does define present. A plain schema validation is not enough: the
  schema allows unknown keys and treats nullable fields as optional, so a recording with a
  removed field, or without a new one, would still pass.
- A fake WebSocket and a replay helper for Vitest.
- `VITE_MOCK=1 npm run dev` replays a recording in the browser.

**Done when.** The recordings pass the strict check, and fail it when a field is added to
or removed from the schema without re-recording.

**Depends on.** UI-10.

#### UI-15 · App shell · M

**Do.**
- Layout: a header with the set clock and the connection state, the main area, a health
  strip.
- Three destinations: Now, Library, Health. The last two are placeholders.
- An error boundary.
- A banner when the connection is stale or offline, and a different one when the engine is
  stalled. The last known data is dimmed, not blanked.
- A toast region for command acknowledgements.
- Full keyboard access.
- No router dependency; a hash switch is enough for three views.

**Done when.** Component tests show each banner and toasts for an accepted and a refused
command, and the shell runs under `VITE_MOCK=1`.

**Depends on.** UI-11, UI-12, UI-13, UI-14.

### Walking skeleton and proof

#### UI-16 · `scripts/dev-ui` · S

**Do.** A bash script that:
- renders fixtures if they are missing (`cargo run -p dj-fixtures --release -- fixtures/out`);
- starts `dj serve fixtures/out --mock --first house_124_am` with `DJ_HOME=target/ui-dev`
  and an empty `--models` directory;
- waits for the `API on http://…` line, then starts `npm run dev`;
- stops both on exit.

**Done when.** One command on a clean clone gives a live page, and nothing under
`~/Library/Application Support/dj` has changed afterwards.

**Depends on.** UI-07. Gains `--allow-origin` when UI-06 lands.

#### UI-17 · Now Playing · M

The first real screen, and the proof that the layers meet.

**Do.**
- The playing track, with a position bar. No bar while the position is null.
- The running transition: its template, from and to, and the time until the outgoing track
  is out.
- Up next, labelled as "next" rather than as a set list.
- A Skip button: pending state, then a toast with the acknowledgement and a countdown to
  `effective_at_s`. A refusal shows its `message`.
- Health strip: xruns, ring headroom (`ring_low_frames / ring_capacity_frames`), render
  p99 against `block_budget_us`, limiter reduction, plan errors. Anything above zero in
  xruns, resyncs or plan errors is shown as a warning.
- Template labels come from an exhaustive map over the generated union, so a new template
  fails the type check until it has a label.

**Done when.** Component tests on recordings cover playing, mid-transition, a null
position, after a skip and a refusal, and the screen works live through `scripts/dev-ui`.

**Depends on.** UI-15, UI-16.

#### UI-18 · End-to-end test and the audio check · L

**Do.** Playwright with Chromium in `ui/e2e/`, and a CI job on `macos-26`, the engine's
only platform. The job builds `dj`, takes the `ui/dist` artifact, renders the four fixtures
`live_cli.rs` uses, starts `dj serve <fixtures> --mock --ui ui/dist` under the rule in
"Before any ticket", and checks:

1. The page loads from `dj serve` itself and shows the `--first` track.
2. Skip produces a toast, then a transition, then a new playing track. A skip starts
   within `skip_max_wait_beats` (16 beats), so this takes seconds.
3. Kill the server: the banner appears. Restart with `--resume`: the page reconnects, sees
   the new `session_id` and shows the resumed track.
4. A screenshot of each state is uploaded. An agent cannot see the UI; these are what a
   reviewer looks at.
5. The kit page, from a build made with `VITE_KIT=1`, passes an automated accessibility
   check in the browser.

**Audio check, a smoke test only.** Two runs of equal length, one with the page open and
one without. In both, `dj_xruns_total` stays 0, and `dj_render_max_microseconds` with the
page is not meaningfully above the run without it. Do not rely on
`dj_render_p99_microseconds`: it is the upper edge of a log2 bucket measured since start,
so it hides anything short of a doubling. The mock device is a sleeping thread, so this
proves little about a sound card; the real check, on real hardware, goes on the visual
checklist in UI-19.

**Done when.** The job passes five times in a row, and the screenshots are visible on the run.

**Depends on.** UI-05, UI-17.

#### UI-19 · Docs and M7 acceptance · S

**Do.**
- `docs/acceptance/m7.md` in the house format: criterion, rule, measured.
- `docs/ui/visual-checklist.md`: what a person must check by eye, the way the listening
  checklist covers ears. Legibility at arm's length in a dark room, touch targets on the
  tablet, motion, and xruns on the real sound card with the page open.
- `AGENTS.md`: UI rows in the command table and `ui/` in the layout. Amend "Developer
  scripts are bash" to allow Node tooling under `ui/`. Add three rules: you cannot see the
  UI, so attach screenshots and never claim it looks good; generated files change only
  through their generator; npm licensing.
- README and `docs/architecture.md`: replace "No UI.", add the UI to the diagram and the
  status table.

**Done when.** Every command in `AGENTS.md` runs as written on a clean clone.

**Depends on.** Everything above. Each earlier ticket updates the docs it touches; this one
is the sweep and the record.

## After groundwork

Not planned here, in rough order of need:

| Item | Why it waits |
|---|---|
| Library screen with `play_next` and `play_soon` | Needs played and queued state per track, so history in the API |
| Start the API before analysis, with a progress phase | Changes start-up order; needs its own ADR |
| Health screen with metrics over time | Nothing blocks it; it is a feature |
| Authentication, rate limits, listening on the LAN | Backlog item from ADR 0016; the booth tablet and guests need it |
| Embed the UI in the `dj` binary | A release-packaging decision; take it with the third-party-notices item |
| Track detail: sections, cues, beat grid, waveform | Needs a per-track endpoint |
| Path-filtered CI with required checks | One change, once checks are required |
| Idempotency across restarts | Backlog item from ADR 0016 |

## Risks

| Risk | Handling |
|---|---|
| A browser on the audio Mac takes CPU from the render thread | Smoke-tested in UI-18; properly checked on real hardware by hand; motion is restrained by default (UI-13) |
| The contract moves while screens are built on it | UI-02 to UI-04 land before UI-10; drift fails CI on both sides |
| Two agents edit the same files | One agent per lane; the table of shared files above |
| The end-to-end test is flaky on a real-time clock | It waits on state with generous limits; five green runs before it counts |
| Node creeps into the Rust build | `cargo test --workspace` must keep passing on a machine without Node; UI-05 takes a directory, not a feature |
| A development run damages the real library or saved session | The `DJ_HOME` rule in "Before any ticket"; UI-16 checks nothing changed |
