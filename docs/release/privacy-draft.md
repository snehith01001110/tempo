# Privacy statement (draft)

> **DRAFT for review by a lawyer; not legal advice; not in force.**
> Written 2026-12-03 by a coding agent for the owner and counsel (M10, RL-09). Every statement
> about the software below was checked against the code at commit 979b4f1; the "Facts behind
> this draft" section says where. If the code changes, the facts must be checked again before
> this is published. Square brackets are placeholders.

## The statement

**[PRODUCT NAME] runs on your Mac and keeps what it learns there.**

- **Your music stays on your Mac.** The software reads the audio files in the folder you
  choose, works out tempo, beats, key, structure and loudness, and plays and mixes them. It
  never uploads your music, or anything derived from it, anywhere.
- **What it stores, and where.** Its library (the analysis of your songs, their waveforms and
  artwork read from the files or their folders), the location of the music folder you last
  chose, the state of the current set, a log of your
  commands, a record of the transitions it played, your ratings of them, and your settings are
  kept in a folder on your Mac ([STATE FOLDER, today `~/Library/Application Support/dj`]). You
  can delete that folder at any time; your music files are not changed by the software.
- **No accounts, no tracking, no analytics.** The software has no user account, sends no usage
  statistics, crash reports or advertising identifiers, and contains no third-party tracking
  code.
- **The network.** The engine opens a connection only on your own Mac (`127.0.0.1`), so that
  its window can talk to it. It makes no connection to the internet, with one exception: if
  you switch update checks on, it asks our update server whether a newer version exists. That
  request reveals your IP address and the version you run to the server that answers it.
  [Update server operator and log retention: to be decided.]
- **Words in songs.** If a future version recognises the words sung in your songs, they will
  be kept on your Mac like the rest of the analysis and never sent anywhere. [Only include
  once the feature exists; see ADR 0042 when written.]
- **Buying from our website.** When you buy a licence, our payment provider ([PROVIDER])
  collects your name, email address, billing address and payment details, and acts as
  [merchant of record / payment processor]. We receive your name, email address and the
  order, and use them to send your licence file, receipts and support replies. [Retention,
  legal basis, and whether marketing email is offered: for the owner and counsel.] The
  website itself [does / does not] use cookies or analytics. [The starter page in `site/`
  loads no third-party resource and sets no cookie.]
- **Your rights.** [Access, correction, deletion and complaint rights for the jurisdictions
  the owner sells into: for counsel.] Contact: [EMAIL].

## Facts behind this draft (for counsel; remove before publishing)

| Statement | Where it was checked (commit 979b4f1) |
|---|---|
| No outbound connection from the engine | No HTTP client crate in any runtime dependency (`Cargo.toml` workspace dependencies; `tokio-tungstenite` is a test-only dependency of `crates/dj-server`). No `TcpStream::connect` in `crates/`. The UI's `fetch` and `WebSocket` go to the page's own origin, the local engine (`ui/src/api/client.ts`, `ui/src/api/status.ts`) |
| The console loads nothing from the internet | No CDN, font or other external URL in `ui/index.html` or `ui/src/` |
| Listens on the Mac only | Default `--listen 127.0.0.1:7878` (`crates/dj-cli/src/play.rs`); host and origin checks (`crates/dj-server/src/guard.rs`, ADR 0019). Today there is no token on the API; RL-05 adds one |
| What is stored and where | `crates/dj-cli/src/paths.rs` (`$DJ_HOME`, else `~/Library/Application Support/dj`): `library.sqlite`, `session.json`, `commands.jsonl`, `folder.txt` (the chosen folder's path) (`crates/dj-cli/src/play.rs`), `transitions.jsonl` (`crates/dj-server/src/record.rs`), `feedback.jsonl` (`crates/dj-server/src/feedback.rs`), `signals.jsonl` (`crates/dj-server/src/signals.rs`) |
| Artwork is read from the file or its folder | `dj_analysis::decode::artwork` (`crates/dj-analysis/src/decode.rs`) |
| Logs go nowhere but the terminal | `tracing_subscriber` writes to standard error only (`crates/dj-cli/src/main.rs`) |
| Music files are not changed | The library opens files to read and hash them (`crates/dj-library`); nothing writes into the music folder (AGENTS.md and plan rule) |
| Folder picker | Today a system dialog through `osascript` (`crates/dj-server/src/folder.rs`); RL-06 replaces it with the app's native open panel. Neither sends anything off the Mac |
| Update checks | None exist today. RL-07 adds Sparkle with an empty feed URL by default, which disables checking |
| Model files | The app does not download models. Developers fetch them with `scripts/fetch-models`; the app bundle will carry the shippable ones inside it (RL-02, RL-06) |
| Sung words | Not built. AN-07 is a spike; `plan.md` reserves ADR 0042 "sung words stay local" |
