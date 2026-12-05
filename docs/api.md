# HTTP and WebSocket API

`dj serve [dir]` plays a live set and answers on `--listen` (default `127.0.0.1:7878`). The
API answers at once: the folder is analysed in the background, and without a folder (and none
remembered from last time) nothing plays until a client chooses one (ADR 0021). The
API runs on its own thread and never touches the audio path (ADR 0016). It answers only a
caller that shows its token (below); still, bind it to localhost.

## Who may call it

Two checks keep a web page in the operator's browser from steering the set (ADR 0019).
Both answer `403` with a reason.

- **Host.** A request must name the server as its bound address, `localhost:<port>` or
  `127.0.0.1:<port>`. `--allow-host <name>` (repeatable) adds a name; without a port it
  means the API's port. This stops DNS rebinding.
- **Origin.** A request that carries an `Origin` header must come from the API's own origin
  (a UI served with `--ui`) or one added with `--allow-origin <origin>` (repeatable), such as
  the UI dev server `http://localhost:5173`. This covers WebSocket upgrades, which CORS does
  not. Requests without `Origin` (curl, scripts) pass.

### The token

Host and Origin checks stop other websites' pages, not another program on the Mac. So the
engine makes a random token at start (64 hex digits) and prints it once
(`API token: …`; with `--ui`, the console's address carries it: `UI on
http://127.0.0.1:7878/?token=…`). A script that starts the engine may choose the token
instead with `DJ_API_TOKEN` (at least 16 letters, digits, `-` or `_`); the engine then
prints `API token: from DJ_API_TOKEN`. `--no-token` turns the check off, for development
and tests only (ADR 0019).

- **Needs the token:** everything under `/v1/` except the two below: every command, the
  event stream, the status, the library, tracks, waveforms, artwork, transitions and
  ratings, since they change the set or name songs.
- **Open:** `GET /v1/licenses` and `GET /v1/metrics` (numbers only, no song), and the console's
  own files.
- **How:** `Authorization: Bearer <token>`, or the query parameter `token=<token>` where a
  browser cannot set a header (the WebSocket, an `<img>`). Without it, or with a wrong one,
  the answer is `401` with `WWW-Authenticate: Bearer` and a sentence saying what to do.
- **The console** is opened at `/?token=…` (`scripts/console` does this); the page moves the
  token out of the address bar into memory (and the tab's session storage, so a reload
  works), and passes it to the display window it opens. A new engine has a new token: open
  the console again from its link.
- **Rate limit.** `POST` requests are limited per client address: 100 at once, refilled at 50 a
  second, far above a held key's repeat. Over it: `429` with `Retry-After: 1`.

```sh
token=…   # the line dj serve printed
curl -s localhost:7878/v1/status -H "Authorization: Bearer $token"
```

## Commands

`POST /v1/commands` with a JSON body:

| Field | Type | Meaning |
|---|---|---|
| `caller` | string | Who sends it (operator, booth tablet, later a guest). Recorded in the command log. |
| `request_id` | string | Chosen by the caller, echoed in the acknowledgement. |
| `idempotency_key` | string, optional | Commands with the same key are applied once; a repeat gets the first acknowledgement, also after the engine restarts (the keys are read back from `commands.jsonl` in the state directory). The `Idempotency-Key` header fills it when the body leaves it out. |
| `kind` | `play_next`, `play_soon`, `skip`, `take`, `veto`, `technique`, `style`, `status` | What is asked. |
| `track` | string | For `play_next`, `play_soon` and `take` (and optionally `veto`): a track id (64 hex digits) or file name (or an unambiguous start of it). |
| `template` | string | For `technique`: one of the planner's techniques (`echo_out`, …). |
| `value` | number | For `style`: the style, 0 (regular) to 1 (funky). |
| `within` | integer, optional | For `play_soon`: the deadline in tracks (default `planner.requests.play_soon_default_within`). |

```sh
curl -s -X POST localhost:7878/v1/commands -H 'Content-Type: application/json' \
  -H "Authorization: Bearer $token" -H 'Idempotency-Key: booth-17' \
  -d '{"caller":"booth","request_id":"17","kind":"play_soon","track":"house_124","within":2}'
```

Response `200`:

```json
{"request_id":"17","accepted":true,"effective_at_s":412.6,"message":"within 2 tracks"}
```

The response fields:

- `effective_at_s` is the output time at which the command audibly takes effect, in seconds
  since the set started.
- `accepted: false` carries the reason in `message`. Examples: an unknown or already played
  track, or a `play_soon` whose deadline would break an earlier one.

Error statuses:

- `400` or `422`: the body is malformed.
- `503`: the control loop did not answer within 2 s.

Semantics (ADR 0015):

- **`play_next`:** the track is the very next one mixed in. If that would push an earlier
  `play_soon` past its deadline, it goes right after that track, and the message says so.
- **`play_soon`:** the track comes within `within` tracks. Bridge tracks are used only when
  they make the worst transition better by the configured margin.
- **`skip`:** a running transition finishes within 4–8 beats. Otherwise the DJ leaves the
  song at the next good moment within `skip_max_wait_s` (60 s), choosing the next song and the
  technique; the message says what and when ("skipping: blend_bass_swap in 6 s, at bar 25").
  Pressed again while pending: sooner, within `skip_max_wait_beats` with a short technique,
  never a cut. A third press changes nothing (ADR 0026).
- **`take`:** the host takes a song from the DJ's shortlist: it is mixed in next, as
  `play_next`, and its transition is recorded as a nudge. "next: echo_out in 72 s, at bar
  81" (ADR 0029).
- **`veto`:** not this song (without `track`, the planned next one): the DJ leaves it out of
  its own choices for `planner.requests.veto_songs` songs and says what comes instead. A
  request for it still plays it. Refused once its transition has started (use Skip).
- **`technique`:** the next transition uses this technique, if the pair allows it, until it
  starts or the next song changes; otherwise refused with the techniques it allows.
- **`style`:** the set plays at this style (0 regular to 1 funky, ADR 0036) from the next
  transition planned; committed transitions keep theirs. `POST /v1/style` with
  `{"value": 0.7}` (optionally `caller` and `request_id`) sends the same command. The status
  says the style (`style`), `session.json` keeps it and every transition record holds the
  style it was planned at.
- **`status`:** changes nothing.

## Feedback

`POST /v1/feedback` rates a transition (ADR 0027):

```json
{"transition": "19ad7c3e2f1-1a2b:3", "verdict": "down", "reasons": ["off_beat", "level_dipped"],
 "note": "kick flammed", "rater": {"kind": "host"}, "request_id": "f-1"}
```

- `verdict` is `up` or `down`. `reasons` are optional, and each must explain the verdict:
  - down: `too_abrupt`, `too_long`, `level_dipped`, `level_jumped`, `off_beat`,
    `keys_clash`, `vocals_clash`, `bass_muddy`, `wrong_moment`, `cut_good_part`,
    `wrong_song`, `too_plain`, `too_busy`;
  - up: `smooth`, `great_moment`, `great_song`, `creative`, `kept_energy`.
- `note` is optional, at most 280 characters, stored as given.
- `rater.kind` is `host` (the default). `guest` is refused until a guest page exists.
- Only the running transition and the latest `feedback.rateable` (2) finished ones can be
  rated, until `feedback.window_s` (180 s) after each ends: ratings are given live. A later
  rating of the same transition replaces the earlier one.
- The answer is an acknowledgement like a command's: `{"request_id": "f-1", "accepted": true,
  "effective_at_s": null, "message": "rated"}`, or `accepted: false` with the reason ("too
  late to rate, or no such transition", "reason off_beat does not explain that verdict", …).
- Each accepted rating is appended to `feedback.jsonl` (see Persistence).

`GET /v1/feedback/summary` (and the status's `feedback` field) counts transitions played and
rated by the host: `set_played`, `set_rated`, `set_up`, `set_down` for this set, and
`all_played`, `all_rated`, `all_up`, `all_down` over every set in the state directory.

## Status

`GET /v1/status` returns the latest status:

```json
{
  "session_id": "19ad7c3e2f1-1a2b",
  "now_s": 412.3,
  "revision": 57,
  "playing": {
    "track": {"id": "5f81…", "name": "house_124_am", "title": "Morning", "artist": null},
    "position_s": 38.42,
    "duration_s": 372.0
  },
  "transition": {"id": "19ad7c3e2f1-1a2b:3", "recipe": "8c1f0e2a9b7d4c11", "template": "blend_bass_swap",
                 "from": {…}, "to": {…}, "start_s": 398.1, "pivot_s": 405.8, "outgoing_end_s": 413.6, "end_s": 413.6},
  "last_transition": null,
  "upcoming": [{"id": "19ad7c3e2f1-1a2b:4", "recipe": "…", "template": "echo_out", "from": {…}, "to": {…},
                "start_s": 560.2, "pivot_s": 562.4, "outgoing_end_s": 562.4, "end_s": 562.4}],
  "requests": [{"track": {…}, "within": null}, {"track": {…}, "within": 2}],
  "metrics": {"xruns": 0, "ring_low_frames": 9216, "ring_capacity_frames": 9600, "render_p99_us": 256,
              "render_max_us": 610, "block_budget_us": 2666, "limiter_reduction_db": 0.4,
              "resyncs": 0, "plan_errors": 0, "dropped_timelines": 0}
}
```

- `session_id` identifies the set. It changes when a new set starts: `dj serve` restarting
  (including with `--resume`), another folder, or play after stop; `now_s` and `revision`
  then start again from zero. A client that sees a new
  id should drop what it derived from the old one.
- `heard_s` is the output time leaving for the device now (HU-07): what is heard, less the
  device's own small latency. `now_s` and everything computed at it run up to the render
  look-ahead (0.2 s) ahead of it, so a screen that must match the sound (a scrolling
  waveform) follows `heard_s`. `playing.rate` is the current track's seconds of audio per
  output second (1 at its own speed). `metrics.output_lufs` is the output's momentary
  loudness (400 ms, K-weighted, the analysis' and audit's definition) and
  `metrics.output_peak_db` its last 100 ms's sample peak.
- `metrics.audio_bytes` and `metrics.stem_bytes` are the decoded mixes and stems the engine
  holds now, and `metrics.audio_budget_bytes` the budget for mixes (`engine.memory.mixes_mb`).
  `metrics.plan_ahead` is how many songs the set plans past the one coming in: 2, or 1 while
  those songs would not fit the budget (very long tracks). Nothing that plays is dropped to
  stay inside it (PF-04, ADR 0037).
- `now_s` is output time since the set (or the resumed set) started, on a 0.1 s grid.
  Everything in a status is computed at that time, so a status changes at most ten times a
  second while a set plays.
- `playing` is `null` only before the control loop first publishes. `position_s` is the
  position in the track's audio, and is `null` while a transition into the track has begun but
  its audio has not (a tempo ramp or an echo build comes first). `duration_s` is the length of
  the track's audio.
- A track shows its file name as `name`, and its `title` and `artist` tags, `null` when the
  file has none.
- `template` is one of the planner's techniques in snake case (`blend_bass_swap`,
  `quick_blend`, `tempo_ramp_blend`, `echo_out`, …); the schema lists them all.
- Every transition has an `id`, `"<session_id>:<n>"` for the set's `n`-th transition counting
  from 1 (a resumed set continues the count), and a `recipe`, a hash of what the DJ will do.
  A planned transition keeps its id while its recipe may change; `(id, recipe)` names
  exactly what was shown or rated (ADR 0027). `pivot_s` is where the outgoing track hands
  over; `end_s` is when the incoming track plays alone.
- `last_transition` is the transition that finished most recently, until the next one
  starts; `null` before the first.
- A transition's `rating` is the host's latest rating of it (`verdict`, `reasons`), or
  `null`; `rateable_until_s` is the output time until which it can still be rated, `null`
  when it cannot be (a planned transition, or one too old).
- A transition's `link` says what linked its incoming song to the set when a link helped
  choose it (TX-11, ADR 0036), else `null`: its `kind` (`title_word`, `double`, `era`,
  `lift`, `contrast`) and its `words`, at most five, for the show's link caption: the shared
  title words; the artist; the decade ("1980s"); the step ("+1" or "+2") then both key codes
  as played; what changes most ("slower", "fewer drums").
- `upcoming` holds the planned transitions that have not started, never the running one. The set beyond them is replanned on every
  event, so there is no fixed set list to show.
- `library` says where the music stands: `state` is `empty` (no folder yet), `analysing`
  (the folder's first tracks are analysed: `starts_after` says how many more before the set
  starts and `starts_in_s` about how long that takes, once known), `ready` (the set plays;
  `pool` is how many tracks it chooses from, and `pending`, when set, how many of the folder
  are still being analysed: each joins the set when it is done, PF-03), `failed` (with
  `message`) or `stopped`; `folder` is the folder chosen last. `playing` is `null` whenever no set plays.
  `without_beat_model` counts the playing set's tracks analysed with the signal-processing
  fallback instead of the beat model; few of them can be beat-matched. Fetching the model
  (`scripts/fetch-models`) makes the next start analyse them again. `work` lists the heavy
  jobs the engine runs beside the music, in order of right of way, each with `what` (e.g.
  "Analysing tracks") and `state`: `running`, `queued`, `paused after an underrun` or
  `paused: memory is short` (ADR 0037). While a set plays only one runs. `stems` (once a
  folder's set has started; ADR 0043) says where the folder's separated stems stand:
  `separator` (its id, e.g. `htdemucs:abaac48b:1`, or `null` with the reason in `note`, such
  as no separator in this build), `ready` and `total` tracks, `separating` (the track being
  separated, or `null`), `cache_bytes` (the stem store on disk) and `full` (the store is at
  `library.stems.cache_gb`: only the plan and the shortlist are separated). The set never
  waits for stems; a track's stems are used from the replan after they are ready.
- A track whose file can no longer be read (moved or deleted while the set plays) is left out
  of the set: never planned again, requests for it dropped, counted in `plan_errors`.
- `requests` lists pending `play_next` and `play_soon` requests in the order they will play.
  `within` is how many more tracks a `play_soon` may take; `null` for `play_next`. Tracks the
  planner adds to reach a `play_soon` are not listed. A request leaves the list once its
  transition is committed.

`GET /v1/events` is a WebSocket. It sends the status as a JSON text message on connect, again
whenever it changes, and again after one second without a change (a heartbeat). The control
loop publishes every 20 ms; unchanged states are not re-sent within the second.

What silence means:

- No message for well over a second: the connection is gone.
- Messages arriving with `now_s` standing still: the server is reachable but the engine is not
  advancing (for example, the output device was lost and is being reopened).

## Music: folder, stop, play

| Request | Does |
|---|---|
| `POST /v1/library/folder` `{"folder": "/Users/me/Music/set"}` | Analyse that folder on the engine's machine and play it once its first `library.start_after_tracks` (2) tracks are analysed (the rest join the set as they are, PF-03; the first `library.opening_tracks` are analysed first, ADR 0037). A set already playing keeps playing until the new one starts, then is replaced. Analysis of a folder chosen before stops. |
| `POST /v1/library/pick` | Open the native folder picker on the engine's Mac (it may stay open for minutes), then the same as above. |
| `POST /v1/stop` | Stop the music, saving the session. The engine and the API keep running. |
| `POST /v1/play` `{"resume": true}` | Play the current folder again: resumed where it stopped, or from the start without `resume` (the body may be empty). |

Each answers with:

```json
{"accepted": true, "folder": "/Users/me/Music/set", "cancelled": false, "message": "analysing; the set starts when the first songs are ready"}
```

`cancelled` is true when the picker was closed without choosing. A refusal (`accepted:
false`) says why: no such folder, nothing playing, already playing. While a set plays its
folder is scanned again every `library.rescan_interval_s`: a file added joins the set when it
is analysed, a file removed leaves it (the playing track plays on).
The folder played last is remembered in the state directory (`folder.txt`), but only
`--resume` plays it again at the next start: otherwise the operator chooses the music each
time.

`DJ_FOLDER_PICKER`, when set in the engine's environment, is a shell command run instead of
the macOS picker; its output is the folder (tests use it).

## Library

`GET /v1/library` lists every playable track, ordered by name. It is built when the set
starts and again whenever tracks join or leave it (PF-03), and answered from memory, without asking the
control loop. It is not paginated.

```json
{
  "session_id": "19ad7c3e2f1-1a2b",
  "folder": "/Users/me/Music/set",
  "tracks": [
    {"id": "5f81…", "name": "house_124_am", "title": "Morning", "artist": null,
     "duration_s": 372.0, "bpm": 124.0, "key": "Am", "key_code": "1m",
     "key_notation": "open_key", "energy": 0.62, "capability": "full"}
  ],
  "letter_key_codes": false
}
```

- `id` and `name` are what commands accept as `track`.
- `bpm` is `null` when the track has no beat grid: a beatless track, or one whose analysis
  failed. `key` and `key_code` are `null` for atonal or percussive tracks too. `energy` is
  `null` only when analysis failed.
- `key_code` is the key's place on the circle of fifths in the notation `key_notation` names;
  today always `open_key`: `1d` (C major) to `12d` and `1m` (A minor) to `12m`, one step a
  fifth (ADR 0041). The console shows keys as names, Open Key codes or both, as its operator
  chooses. Builds before ADR 0041 sent the code under another name, as a number-and-letter
  code.
- `letter_key_codes` says whether this build lets the console also offer number-and-letter
  codes (`8A`); it is `false` in the sellable build (ADR 0041).
- `capability` is what the planner may do with the track: `full` (any technique, including
  beat-synced blends), `unsynced_only` (the grid or meter is not trusted), or
  `plain_crossfade_only` (analysis failed).

## Tracks

What a screen draws a song with (ADR 0028). Answered without the control loop.

- `GET /v1/tracks/{id}`: the track's detail: `track` (as in `/v1/library`), `audible_start_s`
  and `audible_end_s`, `key_confidence`, `limited_because` (why it cannot be beat-matched, in
  plain words, or `null`), `integrated_lufs`, `beats` (seconds), `beats_per_bar`, `bars`
  (`bar`, `time_s` of its first beat), `phrase_starts` (bars), `sections` (`start_s`,
  `end_s`, `role`, `start_bar`, `bars`, and `label`: `kind` intro, verse, hook, bridge,
  breakdown, build, drop or outro with a `confidence`, AN-02), `cues` (`kind`, `bar`, `time_s`), `mix_map` (body
  level, intro, drums start, ending, and every mix point; a point's `vocal` says whether a
  line just ended, how many beats until the next starts and whether it is inside one, and is
  `null` when no source knows the vocals), `overview` (loudness every
  `hop_s` as bytes from `floor_lufs` to `ceiling_lufs`), `waveform` (`key` and `lanes`),
  `art`, `stems` (its stems are ready), `stem_waveform` (`key` and `lanes`, once its stems
  are ready, else `null`), `events` (breakdowns, builds and drops: `kind`, `start_bar`,
  `bars`, `start_s`, `end_s`, `strength`; AN-02), `hook` (its `occurrences` and `strongest`
  bars, AN-04, or `null`), `vocals` (`source` `stems` or `system`, and `lines` as
  `[start_s, end_s]`; `null` when no source knew the vocals at the set's start, AN-03, ST-06),
  `key_margin` (AN-05), `genre`, `year`, `title_words` and `character` (AN-06). `404` for a
  track not in the set.
- `GET /v1/tracks/{id}/waveform`: the waveform, `application/octet-stream`, little-endian:
  magic `DJWF`, version `u32` (1), sample rate `u32`, frames per point `u32`, points `u32`,
  lanes `u8`, one lane code `u8` per lane (`0` low, `1` mid, `2` high, `3` drums, `4` bass,
  `5` vocals, `6` other), then each lane's points, one byte each: `round(255 · sqrt(peak))`.
  The bands are the mixer EQ's own. Made the first time the track is loaded; `404` before.
  With `?v=<key>` (the detail's `waveform.key`) it is cached for good.
- `GET /v1/tracks/{id}/stems/waveform`: its stems' waveform in the same layout, four lanes
  (drums, bass, vocals, other) with the mix waveform's points: each stem's peak. Made when its
  stems are separated; `404` before. With `?v=<key>` (the detail's `stem_waveform.key`) it is
  cached for good.
- `GET /v1/tracks/{id}/art`: the cover: the picture embedded in the file (the front cover
  first), else an image beside it named `cover`, `folder` or `front` (`.jpg`, `.jpeg`,
  `.png`, any case). Only JPEG or PNG, judged by the bytes themselves, at most
  `visuals.max_art_bytes`; sent with `X-Content-Type-Options: nosniff`. `404` without one.
  The detail's `art` is true when the track has a file to look in.

## Transitions

`GET /v1/transitions` lists this set's played transitions, newest first (HU-20): `id`,
`start_s`, `from`, `to`, `template`, `cause`, `cost` and its `parts`, the `predicted` hole
and jump, the host's `rating`, the `measured` numbers once measured, the `style` its
record keeps (null in records before TX-10) and its `link` (null when none, TX-11).

`GET /v1/transitions/{id}` (HU-05) for the running transition, the planned ones the status
lists, and the latest finished ones that can still be rated; `404` otherwise. Built by the
control loop when the plan changes, never per tick:

- what the status says (`id`, `recipe`, `template`, `from`, `to` as track ids, the times),
  the whole `spec` (with its `link`, absent when none, TX-11), the `cause`, the `cost` and its
  `parts` (`link` is what a link took off, zero or negative);
- `shortlist` (the songs the DJ compared, best step cost first, each with its `cost`,
  `parts`, `path_cost` and whether it was `chosen`) and `chosen_rank`, empty when the song
  was not the DJ's own choice;
- `techniques`: the best option of each technique for the pair, cheapest first, for the
  next transition only;
- `decks`, the outgoing then the incoming song, then any clip the transition added (EN-02):
  its `role` (`outgoing`, `incoming`, `tease`, `acapella`, `loop`), the stems it plays
  (`sources`, `null` for the whole track), `warp` (output seconds against the song's
  seconds, where its speed changes), `lanes` (each automation lane it has, as output
  seconds and value), `trim_db`, `native_bpm`, `played_bpm` and `pitch_semitones` at the
  pivot;
- `exit_point` and `entry_point` from the mix maps;
- `prediction`: the mix's predicted momentary loudness and each song's part every `step_s`
  from `start_s`, the predicted hole and jump and the limits the planner tolerates;
- `measured` once it has been played and measured: whether every gate was met, the hole,
  jump and beat offset, the failures, and the measured loudness curve;
- `audition` once an audition has settled it (TX-04, ADR 0034): `auditioned` or
  `predicted` (with the `reason`), the renders made, the `repairs` that made what plays,
  every candidate tried (its variant, the repair that made it, the gates it failed, its
  measured hole and jump) and which one plays (`chosen`). A played transition that was
  auditioned is measured by its audition;
- `style`, 0 (regular) to 1 (funky) (TX-10, SH-10): the set's style while the transition
  waits, the style its record keeps once it has started.

## Schema

`schemas/api.schema.json` describes every type above, one definition each under `$defs`:
`ApiCommand` as the server reads it, and `Ack`, `StatusView` and `LibraryView` (with the types
they contain) as the server writes them. In a response every field is present; a missing value is `null`.
It is generated from `dj-server` and checked by its tests; the UI's TypeScript types
(`ui/src/api/types.gen.ts`) are generated from it (ADR 0018). After changing an API type:
`DJ_UPDATE_GOLDEN=1 cargo test -p dj-server`, then `npm run gen:api` in `ui/`. CI fails when
either file is stale.

## Metrics

`GET /v1/metrics` returns Prometheus text format:

| Metric | Meaning |
|---|---|
| `dj_xruns_total` | Device underruns since start. |
| `dj_ring_low_frames` | Fewest frames left in the render ring at a device callback, over the last second. |
| `dj_ring_capacity_frames` | Ring size (render look-ahead). |
| `dj_render_p99_microseconds` | 99th percentile block render time (upper bucket edge). |
| `dj_render_max_microseconds` | Longest block render time. |
| `dj_block_budget_microseconds` | Real-time budget of one 128-frame block. |
| `dj_limiter_reduction_db` | Deepest limiter gain reduction over the last second. |
| `dj_stretcher_resyncs_total` | Stretcher re-seeks (each a planner bug). |
| `dj_plan_errors_total` | Plans not applied, and dead-air interventions. |
| `dj_dropped_timelines_total` | Timelines dropped by the renderer. |
| `dj_position_seconds`, `dj_timeline_revision` | Where the set is. |
| `dj_heard_seconds` | Output time leaving for the device. |
| `dj_output_lufs`, `dj_output_peak_dbfs` | Momentary loudness and recent sample peak of the output. |

## Licences

`GET /v1/licenses` returns the third-party notices as plain text (`text/plain; charset=utf-8`):
every crate in the `dj` binary, every package in the console's bundle, code vendored inside
crates, and every shippable model, each with its licence text. It is `THIRD-PARTY-NOTICES` at
the repository root, built into the binary; `dj licenses` prints the same text. The file is
generated by `DJ_UPDATE_GOLDEN=1 cargo test -p dj-cli --test notices` (after `npm run notices`
in `ui/` when a UI package changed); CI fails when it is stale. It names no song. The crates
that only a build with the licence check contains (`licence-check`) are listed and marked.

## The product licence

Only a build with the licence check (`scripts/app --licence-check`, RL-08, ADR 0040) has one;
every build is without it by default. Both calls need the token (a licence names a person).

- `GET /v1/licence` returns a `LicenceView`: `checked` (false in a build without the check:
  show nothing about licences), `state` (`off`, `licensed`, `trial`, `ended`), the licensee, id,
  major version and expiry of a valid licence, `trial_days_left` (whole days, rounded up) during
  the trial, and `problem` when a stored licence file was not accepted. The first call starts
  the trial if nothing has.
- `POST /v1/licence` with `{"text": "<the licence file>"}` (at most 16 KB) returns a
  `LicenceAck`: `accepted`, a `message` (who it is for, or why not), and the `licence` as it
  stands after. The engine verifies the file (`dj-licence`) and stores it as `licence.txt` in the
  state directory only when it verifies; a file that does not verify changes nothing. A build
  without the check refuses it (`accepted: false`).

The app adds a file from its menu (Add Licence File…) and shows the line in About; the console's
Health sheet shows where it stands and takes a file too.

## Serving the UI

`dj serve <dir> --ui ui/dist` also serves a built UI at the API's address, so the page and the
API share one origin (ADR 0018). Every file under the directory is read into memory at
start-up, before analysis; a directory without `index.html` fails at once.

- `GET /` and any path outside `/v1` that is not a file return `index.html` (the UI routes on
  the client). An unknown path under `/v1` is `404`.
- Files under `assets/` carry a content hash in their names and are cached for a year
  (`immutable`); everything else, `index.html` included, is `no-cache`.
- Requests never read the file system, so no path can reach a file outside the directory.

Without `--ui`, nothing is served outside `/v1`.

## Persistence

In `--state-dir` (default `$DJ_HOME`):

- `session.json` is written atomically every `engine.output.persist_interval_ms` and on exit.
  It holds the sounding track and its position, the tracks played before it, the forced queue,
  the `play_soon` deadlines, which queued tracks were requested (rather than added by the
  planner as bridges) or taken from the shortlist, the vetoes, a forced technique and the
  style.
- `commands.jsonl` gets one line per command: arrival time, the command with its caller,
  request id and idempotency key, and the acknowledgement. Changes of the set's pool are
  logged the same way, with caller `library` and kind `library` (`added` and `removed` track
  ids); the first of a set names the tracks it started with, so replaying the log gives the
  same set (PF-03).
- `transitions.jsonl` gets one line per transition when it starts sounding (ADR 0027), with
  `"kind": "transition"`: its `id` and `recipe`, the time (`at_unix_ms`), the two tracks
  (`from`, `to`: id, name, tags, BPM, key and confidence, length), the planner's `spec`, the
  placed times, the exit and entry mix points (`exit_point`, `entry_point`) and where they
  fall as a share of each song (`exit_share`, `entry_share`), the `cost`, the `predicted`
  hole and jump, the `cause` (`planned`, `skip`, `sooner`, `request`, `nudge`, `dead_air`),
  `cut_short`, `style` (null for now), the `situation` the planner saw (tracks played before,
  position, pitch and free time of the outgoing track), the `build` (commit, planner
  version, analysis provenance, planner settings digest) and the `timeline` excerpt (the two
  clips and the master lanes). It names your music: it is never committed.
  About 12 s after a transition is over, a background thread renders it again (each song
  alone over its whole clip, the mix around it) and appends a line with `"kind":
  "measured"`: the `id`, `recipe`, the audit's `scorecard` (ADR 0022), the mix's momentary
  loudness around it (`mix_momentary` every 0.1 s from `mix_start_s`) and whether every gate
  was met (`passed`). It runs at background priority, reuses the loaded audio, and stops for
  the set (a `measuring_stopped` signal) if the engine underruns while it works;
  `dj feedback measure <dir>` measures what is left.
- `feedback.jsonl` gets one line per accepted rating, with `"kind": "rating"`: the time
  (`at_unix_ms`, and output time `at_s`), the `transition` id and its `recipe` when rated,
  `verdict`, `reasons`, `note`, `rater` and `caller`. A restart starts a new session with new
  ids, so earlier ratings are not shown again; they stay in the file for the report.
- `signals.jsonl` gets one line per signal nobody had to tap (ADR 0027), with `"kind":
  "signal"` and `signal` one of `skip`, `sooner`, `skip_during_transition`, `play_next`,
  `play_soon`, `stop`, `folder_changed` (and later `take`, `veto`, `technique`): the time,
  the transition that finished last, the track heard and where in it (`track_share`), for a
  skip the transition it `causes`, for a request its `target`, whether it was `accepted`, and
  `soon_after_transition` when a skip came within 30 s of a transition's end (it may be
  about the transition or about the song).

`dj play --resume` or `dj serve --resume` starts from `session.json`. The track fades in over
2 s at its saved position, with history, queue and deadlines kept.
