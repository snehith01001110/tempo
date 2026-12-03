# Feedback loop and host UI: plan (M9)

> **Continued in M10 (2026-12-03).** Done: FB-01 to FB-08, HU-01 to HU-21, HU-23 and the
> display half of HU-22 (results: `docs/acceptance/m9.md`). The engine half of HU-22 (stem
> lanes in the waveform data) continues as ST-04, and stems on screen as SH-10, in
> `docs/m10/`. The M10 show (`docs/m10/4-show.md`, ADR 0031) replaces decisions D5 and D7 and
> the "nothing pulses on the beat" rule (`docs/m10/plan.md` section 1). The text below is kept
> for the record.

Status: executed 2026-12-02 except HU-22's engine half, which waits for stem separation
(TR-07). Results: `docs/acceptance/m9.md`. Written to be executed ticket by ticket by a coding
agent. Read `AGENTS.md`, `docs/architecture.md`, `docs/transitions/plan.md` (M8) and ADRs 0016,
0018 to 0023 and 0026 first.

Two things the owner asked for:

1. **A feedback loop.** The owner listens through the console and finds some transitions good
   and some bad. Rating them must be quick, every rating must be tied to exactly what the DJ
   did, and the effect of a change must be a number. Later, other hosts and guests rate too.
2. **A new host UI.** Waveforms, later stems, the songs being chosen and aligned: "very
   programmatic and scientific", and "as intuitive as Robinhood, super satisfying, aesthetic and
   practical".

This plan replaces TR-16, TR-18 and the rating part of TR-17 in `docs/transitions/plan.md`.

## 1. Decisions the owner has made (2026-12-02)

| # | Question | Decision |
|---|---|---|
| D1 | When to rate | **Live only**, in the console, while the set plays. No review screen for rating later. |
| D2 | What a rating is | **Thumbs up or down, with optional one-tap reasons both ways** (what was wrong, or what was good). |
| D3 | What ratings do | **Report now, learning later.** Every rating is stored with the transition's full recipe; a report and a replayable benchmark turn ratings into numbers; automatic tuning waits for a few hundred ratings. |
| D4 | Who rates | **Hosts first; guests later.** The data and the API leave room for a guest page; guest ratings stay apart from the host's. |
| D5 | Screens | **Two surfaces:** a big-screen display for the room, and a control screen. |
| D6 | Where the controls are | **On the Mac's own screen.** The Mac drives the TV or projector as a second display. A phone remote is not in this plan. |
| D7 | Character of the display | **Calm, then scientific.** One clean hero waveform while a song plays alone; the screen opens into the dense view when the DJ chooses and mixes, then settles. |
| D8 | When the choice is shown | **Staged before the mix.** About 30 to 45 s before each transition the display plays the real decision back as a sequence. Every number is real; only the timing is staged. |
| D9 | Steering | **Nudge the DJ's choices:** see its shortlist with reasons, take another candidate, veto the pick, ask for a different technique. The DJ keeps the timing and the mixing. Every override is also feedback. |
| D10 | Waveform colour | **By stem; frequency bands until stems exist.** The same colour slots show bass, mids and highs now, and drums, bass, vocals and the rest once TR-07 lands. |
| D11 | Artwork | **Yes, where files have it**, on both screens; a generated tile otherwise. |
| D12 | Order | **Feedback first, then the UI; stems (TR-06 onward) as a parallel lane.** |

## 2. What exists today

Read from the code on 2026-12-02 (commit `672a3b8`).

**Console (`ui/`).** React 19, TypeScript, Vite, CSS Modules on design tokens
(`ui/src/design/tokens.css`), no runtime dependency besides React. Three hash routes: Now,
Library (placeholder), Health (placeholder). One WebSocket (`/v1/events`) feeds a small store
(`ui/src/api/status.ts`); a `Clock` advances positions between messages, ten ticks a second,
paused when the page is hidden. Tests: Vitest on recorded statuses
(`ui/src/test/fixtures/`, written by `scripts/record-ui-fixtures`), Playwright end to end
with screenshots and an axe check, and `e2e/audio.spec.ts`, which proves an open console does
not disturb the engine.

**What the API gives a screen.** `GET /v1/status` and `/v1/events` (ten a second): the track
heard and its position, the running transition (technique, from, to, start, end of the
outgoing track), upcoming transitions, requests, a pending skip, the library's state, health
counters. `GET /v1/library`: every track with BPM, key, energy and capability. Commands:
`play_next`, `play_soon`, `skip`.

**What it does not give, and the new UI needs.**

| Need | Today |
|---|---|
| A waveform | Nothing is computed or served. Analysis has loudness in 100 ms blocks and a low-band envelope, not drawable peaks. |
| Beat grid, sections, mix points of a track | Stored in the analysis (`TrackAnalysis`: `grid`, `sections`, `mix_map`), not served. |
| Artwork | Not read (`symphonia` 0.6 exposes embedded pictures as `Visual`). |
| Why the DJ chose a song | The planner keeps one total cost per option (`Choice::cost`); the parts (tempo, key, energy, level, predicted hole and jump, technique) are added up and forgotten. The shortlist it compared is not kept. |
| How two songs are aligned | The compiled timeline has it (warp anchors on every beat of a blend, gain and EQ lanes), but only the engine sees the timeline. |
| The predicted loudness curve | `dj-planner/src/predict.rs` computes it per option and returns only the hole and the jump. |
| The output level | The engine reports limiter reduction only. |
| An id for a transition | None. A transition is "the one from A to B". |
| A record of what was played and why | `commands.jsonl` (commands) and `session.json` (resume). Transitions are not recorded. |

**Facts the design leans on.**

- The planner is deterministic and replans only when something changes (a request, a skip, a
  file gone). The next transition is fixed minutes ahead and is committed 0.5 s before it
  starts (`LEAD_S`). A staged reveal 30 to 45 s ahead therefore shows the plan that will
  happen, unless the host steers, in which case the reveal restarts.
- The status says which track is heard (the outgoing one until halfway through a transition,
  never before the incoming one sounds) and its position. During a transition both songs'
  positions follow from the timeline's warp anchors and the output time.
- The audit (`dj-audit`, ADR 0022) measures a transition from rendered audio: hole, jump, exit
  and entry level, bass clash, beat offset, downbeats, key clash, phrase, stretch. It runs
  offline about fifty times faster than real time (983 minutes of set audited in 20
  minutes). Compile records the planner's prediction with each placed transition
  (`PlacedTransition::predicted`).
- The engine and the browser share one Mac. Audio comes first (AGENTS.md): anything the UI
  draws is paid for in CPU and GPU the render thread may want.

## 3. The feedback loop

### 3.1 The loop

```
 play ──► record the recipe ──► rate (thumbs + reasons) ──► measure the audio
   ▲                                                              │
   │                                                              ▼
 change the DJ ◄── benchmark (replay rated cases) ◄── report (what fails, and why)
```

1. **Record.** Every transition gets an id and a record of exactly what the DJ did and what it
   expected: the two songs, the mix points and what was sounding there, the technique and its
   parameters, the cost and its parts, the shortlist it beat, the predicted hole and jump, what
   caused it (planned, skip, request, nudge), and which build and settings produced it.
2. **Rate.** While it is fresh, the host taps thumbs up or down and, if they like, reasons.
   Skips, "sooner", vetoes and other nudges are recorded as signals without asking.
3. **Measure.** After each transition the engine re-renders it offline, in the background, and
   scores it with the audit's scorecard, so every rated transition has measured numbers, not
   only predicted ones.
4. **Report.** Approval (thumbs up over all thumbs) overall, per technique, per build over
   time, with honest intervals; reasons counted; which measurements separate good from bad;
   and the two lists that drive the work: *blind spots* (the numbers said fine, the host said
   bad: a measurement is missing) and *false alarms* (the numbers said bad, the host said
   good: a gate is wrong).
5. **Benchmark.** Rated transitions are a regression set. After a change, each rated situation
   is planned again by the new build: a thumbs-down case should come out differently, with the
   measurement behind its reason improved; a thumbs-up case should come out the same, or no
   worse. That is a number before anyone listens.
6. **Change, then listen again.** The only proof is the approval of the next sets. The report
   shows it per build.

### 3.2 What "measurable" means here

- **Approval** = up / (up + down), shown with a 95 % Wilson interval, never as a bare
  percentage. Thirty ratings at 70 % are "52 to 83 %".
- **Coverage** = rated transitions / transitions played. Low coverage biases approval (people
  rate what annoys them), so the report shows both.
- **Comparing two builds** needs volume: telling 60 % from 75 % approval with the usual
  confidence takes about 150 ratings per build. Until then the benchmark and the reasons carry
  the argument, and the report says "not enough ratings to compare" instead of a verdict.
- **Reasons map to measurements**, which is what makes a rating actionable:

| Reason (down) | Measurement it points at |
|---|---|
| Volume dipped | S1 hole, S3 exit level, S4 entry level |
| Volume jumped | S2 jump |
| Off beat | S7 beat offset, S8 downbeats |
| Keys clash | S9 key clash, and key confidence |
| Vocals clash | S6 (needs stems, TR-07) |
| Bass muddy | S5 bass clash |
| Wrong moment, cut off a good part | S10 phrase; the mix point's attributes (what was sounding, where in the song) |
| Too abrupt, too long | Technique and length |
| Too plain, too busy | Technique |
| Wrong next song | Song choice: tempo gap, key relation, energy step; not the transition |

A thumbs down whose reason's measurement passed its gate is a blind spot by definition.

### 3.3 Reasons

One tap each, optional, at most six shown per verdict. Snake case on the wire.

- **Down:** `too_abrupt`, `too_long`, `level_dipped`, `level_jumped`, `off_beat`,
  `keys_clash`, `vocals_clash`, `bass_muddy`, `wrong_moment`, `cut_good_part`, `wrong_song`,
  `too_plain`, `too_busy`. The console shows the six most relevant first (by technique; later
  also by what the host has picked before, HU-18) and the rest behind "more".
- **Up:** `smooth`, `great_moment`, `great_song`, `creative`, `kept_energy`.

The list lives in one place (`dj-core`), is part of the API schema, and changes only with a
note in the acceptance record, because old ratings must stay readable.

### 3.4 Where it is stored

In the state directory (`$DJ_HOME`, or `target/console` under `scripts/console`), append-only
JSON lines, one file per kind, joined by transition id:

- `transitions.jsonl`: the record (3.1 step 1), and later a `measured` line per transition.
- `feedback.jsonl`: ratings. A later rating of the same transition by the same rater replaces
  the earlier one in reports; both lines are kept.
- `signals.jsonl`: skips, "sooner", vetoes, takes, technique changes, stops, requests.

These files name the owner's music. They are never committed; only aggregate numbers are
recorded in `docs/acceptance/m9.md`, as with the audit (ADR 0022).

### 3.5 Guests, later

The feedback API takes a `rater` with a `kind` (`host` now, `guest` later). Guest ratings will
go to their own file and their own columns in the report: a guest hears the room and has not
heard the alternatives; a host hears the mix. Nothing guest-facing is built in this plan (it
needs the authentication and rate limits already on the backlog, ADR 0016).

## 4. The host UI

### 4.1 What the research found

Sources are in section 10; what could not be verified is marked there.

**DJ software** (Serato, rekordbox, Traktor, djay, VirtualDJ, Engine DJ, Mixxx). Every one
shows two waveforms per deck: the whole track (where am I, what is coming) and a zoomed one
scrolling past a fixed playhead. Stacked parallel waveforms are the standard aid for seeing
two songs line up. The beat grid is drawn as beat lines with heavier, sometimes numbered, bar
lines; phrases or sections are labelled. BPM, key and time remaining are always on. Colour by
frequency is the norm, and red for bass, green for mids, blue for treble is the most common
scheme. Stems are drawn either as separate lanes (Traktor: drums, bass, other, vocals; djay:
a lane shrinks as its level drops) or by removing what is muted from one waveform. There is no
colour convention for stems across vendors, so lanes need names, not colour alone.

**Robinhood.** One big number and one chart, both animating when the value changes; colour
that carries state across the whole screen; cards that open from where they sit; a chart you
scrub with a finger; every action confirmed in words. Its confetti was removed in 2021:
celebration effects age badly. There is no primary source for "progressive disclosure" or
haptics; the expanding card is the nearest thing.

**Instrument interfaces** (Linear, Teenage Engineering, loudness meters). Few colours, each
tied to one meaning everywhere; tabular numerals, right-aligned, with fixed precision and
units; structure felt through alignment rather than boxes; detail one level away, never more
than two.

**Rating products.** Thumbs get several times more ratings than stars. Ask after the event,
never interrupt, keep it dismissible, offer three to nine reasons, say what the rating feeds.
Skips resemble thumbs down but are not the same thing: keep them as a separate, weaker signal.

**A screen across a room.** Body text about 28 to 30 px on a 1080p screen, never under 23;
text kept inside the inner 90 %; less saturated colours; no subtle colour differences (TVs
vary). No more than three flashes a second (WCAG 2.3.1), and a large screen is not exempt as a
"small area": a pulse on every beat reaches that limit at 180 BPM.

**The web platform.** Opening a second window, dragging it to the TV and going fullscreen
works in every browser. Placing it on the TV automatically (Window Management API) works in
Chrome and Edge only. Waveform libraries with usable data formats are LGPL or GPL (peaks.js,
waveform-data.js, audiowaveform) and cannot be used here; the technique (peaks computed
ahead, only the visible window drawn, layered canvases) needs no library.

### 4.2 Principles

1. **One hero.** Robinhood has the chart and the price. This has the waveform and the time to
   the next mix. Everything else is smaller and quieter.
2. **Everything shown is real.** Each number and each moving line comes from the engine: the
   analysis, the plan, the timeline or a meter. Nothing moves for decoration. Where the timing
   of what is shown is staged (the reveal, D8), the values are still the real ones.
3. **Calm by default, dense on demand.** The display opens up by time (when the DJ chooses and
   mixes); the control screen opens up by touch (a card opens in place). Never more than two
   levels.
4. **One encoding everywhere.** A colour means one kind of sound on every screen. The song
   leaving is always above the song arriving. Time runs right to left past a fixed playhead.
   Numbers carry units, tabular digits and a fixed precision.
5. **Steering takes one press and answers in words.** Every command is acknowledged with what
   will happen and when, as Skip already is.
6. **Audio first.** The display has a frame budget and a test that the engine does not notice
   it (HU-21).
7. **Satisfying means precise, not loud:** things move from where they were instead of
   appearing, land with a short ease-out, numbers roll to their new value, a press answers
   within 100 ms. No confetti, no flashing, no beat strobe.

### 4.3 What is shown, and where

| What | Display | Control | Comes from |
|---|---|---|---|
| Song heard: title, artist, artwork | yes | yes | status, HU-03 |
| Zoomed waveform at the playhead, by lane | hero | no | HU-01, HU-11 |
| Whole song: shape, sections, mix points, played part | yes | yes, small | HU-02 |
| Beat grid: beats, numbered bars, phrase starts | yes | no | HU-02 |
| BPM as played (and the stretch), key (Camelot and name) | yes | yes | HU-02, HU-05 |
| Time left; time to the next mix | the big number | yes | status |
| Next song, technique in plain words, where it leaves and enters | from the reveal on | always | status, HU-05 |
| The shortlist, each with its score and the score's parts | reveal | Next card | HU-04 |
| Two songs on one beat grid; stretch and pitch | reveal, mix | no | HU-05 |
| What the DJ's hands do: faders, EQ, filter, echo | mix | no | HU-05 |
| Predicted level, then the measured level over it | reveal, mix, settle | no | HU-05, HU-07, FB-05 |
| Output level | yes, small | yes, small | HU-07 |
| Rating, skip, steering, requests, search | **never** | yes | FB-02, HU-06, commands |
| Engine health | only "connection lost" | yes | status |
| What was played, how, and how it was rated | no | Set log | FB-01 |

The display is for the room: it never shows a control, a rating or an error other than a
lost connection. That is this plan's default; the owner can change it.

### 4.4 The display: scenes

The display is always in exactly one scene. A pure function (the director, HU-12) picks it
from the status, the next transition's detail and the clock.

**Solo** (a song plays alone). Calm.

```
┌────────────────────────────────────────────────────────────────────────────────────────┐
│ LISTENING                                                           124.0 BPM   8A Am  │
│                                                                                        │
│ ┌──────┐  Song title                                              NEXT MIX IN          │
│ │ art  │  Artist                                                     2:41              │
│ └──────┘                                                                               │
│                                                                                        │
│  LOW  ▂▃▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃│▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃▅▇      │
│  MID  ▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅│▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂      │
│  HIGH ▁▁▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁│▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁▂▃▂▁▁▂▃      │
│       ┆   ┆   ┆   ┃61 ┆   ┆ │ ┆   ┃62 ┆   ┆   ┆   ┃63 ┆   ┆   ┆   ┃64   ▼ chorus       │
│                                                                                        │
│  ▁▂▃▄▅▆▇▇▇▆▅▄▃▂▁▁▂▃▄▅▆▇▇▇▇▇▆▅▄▃▂▁▂▃▄▅▆▇▇▇▇▆▅▄▃▂▁▁▂▃▄▅▆▇▇▇▇▇▆▅▄▃▂▁▁    1:52 / 4:33      │
│  intro    │ verse      │ chorus     │ verse     │ chorus     ▼ mix  │ outro            │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

- The zoomed waveform shows 16 s of output time, playhead a third from the left; lanes
  stacked, each labelled; beat ticks, numbered bar lines, flags where a phrase or section
  starts.
- The overview shows the song's shape with its sections named, the part played dimmed, and
  the point where the DJ will leave marked.
- The next song is not named here: the reveal does that (D8).

**Reveal** (from about 40 s before a transition until it starts). The real decision, played
back in steps. Each step keeps what the step before put on screen.

| Step | About | Shows |
|---|---|---|
| Candidates | 8 s | The shortlist as tiles (artwork, title, BPM, key), each with its total score and a bar split into the score's parts (tempo, key, energy, level, moment, technique). Lower is better; the screen says so. |
| Lock | 4 s | The chosen tile moves out and grows; the others stay a moment with their totals, then leave. If the choice was not the cheapest single step, a line says why: "chosen for what follows". |
| Align | 10 s | The chosen song's waveform comes in under the current one, first at its own tempo, then stretched and slid until the two beat grids meet. Readouts: "128.0 → 126.0 BPM (−1.6 %)", pitch shift if any, where it leaves ("bar 97, end of chorus") and enters ("bar 9, drums in"). |
| Plan | 8 s | The technique in plain words, its fader and EQ curves over the overlap, and the predicted level curve with its numbers against their limits ("hole 0.8 LU, limit 3.0"). |
| Hold | rest | A countdown in bars: "in 8 bars". |

- Less time than that (after a skip, or a short stay): the steps shorten in proportion, each
  no shorter than 1.5 s; under 8 s only Align and Plan show, together.
- The cause is named when it is not the DJ's own choice: `REQUEST`, `SKIP`, `HOST PICK`. A
  request or host pick has no Candidates step.
- The plan changing during the reveal (a nudge, a skip, a request) restarts it from Lock with
  the new values.
- The Align animation starts from a true state (the song at its own tempo, placed at its
  entry point) and ends at the true state (the timeline's warp). The frames between are an
  interpolation and nothing else is.

**Mix** (while the transition runs). Dense.

```
┌────────────────────────────────────────────────────────────────────────────────────────┐
│ MIXING · bass swap · bar 5 of 16                                   126.0 BPM   8A → 9A │
│ A  Song title · Artist                    124.0 → 126.0 BPM  +1.6 %                    │
│  LOW  ▂▃▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃│▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁   low lane falls as the bass is cut │
│  MID  ▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅│▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁                                   │
│       ┆   ┆   ┆   ┃   ┆   ┆ │ ┆   ┃   ┆   ┆   ┆   ┃      one grid for both songs       │
│  MID  ▁▁▂▂▃▃▄▅▅▆▅▃▂▁▁▂▃▅▆▅▃▂│▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆▅▃▂▁▁▂▃▅▆       │
│  LOW  ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁│▂▃▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃▅▇█▇▅▃▂▁▂▃▅▇    │
│ B  Song title · Artist                    128.0 → 126.0 BPM  −1.6 %   +0 st            │
│                                                                                        │
│ FADER A ▔▔▔▔▔▔▔▔╲____    LOW A ▔▔▔▔▔│____    LEVEL  predicted ──  measured ●           │
│ FADER B ___╱▔▔▔▔▔▔▔▔▔    LOW B _____│▔▔▔▔    −14.2 LUFS   hole 0.8 LU   limit 3.0      │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

- Both songs are drawn in output time through their warp maps, so beats that sound together
  are drawn together. The grid between them is the proof of alignment.
- A lane's height follows what the mixer lets through (fader and that band's EQ), so a bass
  swap is seen as one low lane falling while the other rises.
- Only the controls this technique moves are drawn as curves, each with a dot at now and its
  value.
- The predicted level is a line; the measured output level is a dot that draws its own trail
  over it.

**Settle** (about 10 s after the transition ends). The arriving song moves up into the hero
position; a result line stays a few seconds: the technique, its length, and the measured
numbers once FB-05 has them ("hole 1.2 LU · beats 4 ms"), each marked pass or miss in words.
Then Solo.

**Other scenes:** *Idle* (no music chosen: the name of the app and "choose music on the
control screen"), *Analysing* (how many songs are left, as the status reports it),
*Stopped*, *Connection lost* (the last picture dimmed, with the words).

### 4.5 The control screen

One page on the Mac's own screen, mouse and keyboard, no scrolling at 1280 × 720.

```
┌──────────────────────────────────────────────────────────────────────────────────────┐
│ ▣ Song title · Artist    ▁▃▅▇▇▅▃│▂▁▃▅▇▅▃▂▁   1:52 / 4:33   124.0 BPM  8A      ● OK   │
├─────────────────────────────────────────────┬────────────────────────────────────────┤
│ NEXT   in 2:41 · leaves bar 97, end of      │ HOW WAS THAT?   echo out into Song A   │
│        chorus                               │    [ Good  G ]      [ Bad  B ]         │
│ ▣ Song B · Artist       bass swap, 16 bars  │    too abrupt · off beat · level       │
│ why: same key · 2 BPM apart · energy up     │    dipped · wrong moment · more        │
│ [ Not this one  N ]  [ Technique ▾ ]        ├────────────────────────────────────────┤
│ [ Skip  S ]                                 │ REQUESTS                   [ Search / ]│
│ ── also considered ───────────────────────  │ 1  Song X          next                │
│ ▣ Song C   2.61   key ▂ energy ▅   [ Take ] │ 2  Song Y          within 2 songs      │
│ ▣ Song D   2.80   tempo ▆          [ Take ] │                                        │
│ ▣ Song E   3.02   level ▅          [ Take ] │                                        │
├─────────────────────────────────────────────┴────────────────────────────────────────┤
│ Display: screen 2, fullscreen · sync +40 ms   [ Open ] [ Identify ]   rated 14 of 22 │
└──────────────────────────────────────────────────────────────────────────────────────┘
```

- **Now strip:** what is heard, the whole-song overview with the playhead, time, BPM, key, a
  health dot that opens the health details. Moving the pointer over the overview inspects
  (bar, section, level at that point); it never seeks: the DJ keeps the timing (D9).
- **Next card:** the pick, when and where, the technique in plain words, one line of why
  built from the score's parts. Below it the shortlist, each with its total, its weakest and
  strongest part, and **Take**. **Not this one** vetoes the pick. **Technique** lists the
  techniques this pair allows with their scores. Each answer comes back in words ("Song C
  next: echo out in 1:12, at bar 81").
- **Rate card:** FB-03, carried over.
- **Requests:** the queue and a search box over the library (title, artist, file name) with
  "next" and "soon".
- **Foot:** the display's state and its sync offset; this set's rating count.
- Library, Set log and Health are separate views behind three quiet links.
- Every action has a key, shown on it; `?` lists them. Keys never act while a text field has
  focus.

### 4.6 Encodings

These are starting values. The executor cannot see; HU-08 turns them into tokens with tests,
and the owner judges them by eye at the stop in section 8.

**Colour means one thing.**

| Meaning | Token | Dark | Used for |
|---|---|---|---|
| Bass, and LOW until stems | `--lane-bass` | `#ff6a4d` | lane, EQ low curve |
| Other instruments, and MID until stems | `--lane-other` | `#35d6a4` | lane, EQ mid curve |
| Drums, and HIGH until stems | `--lane-drums` | `#5aa9ff` | lane, EQ high curve |
| Vocals (not used until stems exist) | `--lane-vocals` | `#ffd166` | lane |
| Playhead, grid, text | existing text tokens | | never a lane colour |
| Something to press | `--color-accent` | existing | control screen only |
| Pass, caution, miss | `--color-ok`, `--color-warn`, `--color-danger` | existing | always with a word |

- Red for bass, green for mids and blue for treble follows the scheme DJs know from Serato
  and djay; vocals get the one colour that is new when stems arrive.
- Lanes are always labelled (`LOW`, `MID`, `HIGH`, later `DRUMS`, `BASS`, `VOCALS`, `OTHER`).
- Tests: each lane colour has at least 3:1 contrast on every surface it is drawn on; every
  pair of lane colours stays apart under simulated protanopia and deuteranopia (HU-08 fixes
  the measure and the threshold in the test).

**Type.** The system fonts of the Mac it runs on: `system-ui` for words, `ui-monospace` for
numbers, bar counts and state labels, always `tabular-nums`. No font is bundled (the usual
font licence, OFL, is not on the allow list; see section 8). On the display, sizes follow the
screen's height so a 1080p TV gets: big number 130 px (12vh), song title 54 px (5vh), body
30 px (2.8vh), smallest label 24 px (2.2vh). Nothing is placed in the outer 5 % of the screen.

**Numbers.** One precision per quantity, everywhere: BPM one decimal; stretch one decimal
with sign and `%`; level one decimal with `LU`, `LUFS` or `dB`; time `m:ss`; bars as whole
numbers; scores two decimals. A value that is not known is `—`, never 0.

**Motion.**

| Token | Value | For |
|---|---|---|
| `--motion-press` | 100 ms | a control answering a press |
| `--motion-move` | 240 ms | a card opening, a value rolling |
| `--motion-scene` | 600 ms | a scene change, a tile becoming a deck |
| easing | `cubic-bezier(0.2, 0, 0, 1)` | everything that lands |

- No element changes brightness more than three times a second, at any size. Nothing pulses
  on the beat: the beat is seen as the grid passing the playhead.
- With Reduce Motion on in macOS (`prefers-reduced-motion`), or the display's own "calm"
  switch, scene changes cross-fade, the reveal shows each step's final frame, and the
  waveform still scrolls.

### 4.7 How it is drawn

- **Data.** Per song: its detail (HU-02), its waveform (HU-01) and its artwork (HU-03), each
  fetched once and cached by the browser. Per transition: its detail (HU-05) with the decision
  trace (HU-04), fetched when the plan changes. Ten times a second: the status, with the time
  that is heard and the output level (HU-07).
- **Waveforms** are drawn by this project's own code on Canvas 2D, with no library: peaks
  computed by the engine ahead of time, only the visible window drawn, the waveform on one
  canvas and the playhead and markers on another above it, words in the DOM. The drawing code
  sits behind one interface so a WebGL or worker version can replace it if the frame budget
  is missed (HU-21).
- **Time.** The picture must match the sound. The status says what has been rendered, which
  is up to 0.2 s ahead of what is heard, and a TV adds its own delay. HU-07 reports the heard
  time; HU-10 turns ten statuses a second into a steady 60 fps clock; the control screen has
  a sync offset for the TV.
- **Windows.** The display is the same app at another route, opened from the control screen
  as its own window. The host drags it to the TV once and presses a key for fullscreen; in
  Chrome the app can place it. Each window has its own connection to the engine, so the
  display keeps running if the control window closes.

## 5. Order of work

```
Lane 1 (now):   FB-01 → FB-02 → FB-03 → FB-04 ─► the owner rates from today's console
                HU-04 (decision trace, so later records say why)
                FB-05 → FB-06 → FB-07 → FB-08  ─► report and benchmark
Lane 2 (UI):    HU-01, 02, 03, 05, 06, 07      data the screens need
                HU-08 → stop: the owner looks at the mock-ups
                HU-09, 10, 11                  foundations
                HU-12 → 13 → 14 → 15 → 16      the display
                HU-17 → 18 → 19 → 20           the control screen
                HU-21, HU-23                   proof, hand-over
Lane 3 (stems): TR-06 onward in docs/transitions/plan.md, in parallel; then HU-22
```

- Lane 1 comes first and is small: the owner is already listening, and every set played
  before FB-03 is a set of ratings lost.
- HU-04 is pulled forward because a rating recorded without the score's parts and the
  shortlist is worth less to the report.
- Within lane 2 the data tickets have no order among themselves. Today's console keeps
  working until HU-17 replaces its Now view in one commit.
- Lane 3 touches analysis and the engine, not the UI, and can run beside lane 2. Two agents
  working at once must not both change the API schema in the same hour: regenerate, do not
  merge, the generated files.

## 6. Rules for the executor

Section 7 of `docs/transitions/plan.md` holds here too. In addition:

- **You cannot see.** Never write that a screen looks good. Every scene and every card state
  has a screenshot written by the end-to-end tests from the fixture set; look at them. What
  only eyes can judge goes on `docs/ui/visual-checklist.md`.
- **The owner's music stays private.** `transitions.jsonl`, `feedback.jsonl`, `signals.jsonl`,
  reports, clips and any screenshot taken with real music stay under `target/` or the state
  directory. Only aggregate numbers go in a commit or a doc.
- **Planning must not change by accident.** HU-04 and HU-05 only expose what the planner
  already computes: the example timeline, the M3 and M8 acceptance records and the fixture
  audits must come out unchanged. HU-06 changes what is planned only when the host asks.
- **Audio first, measured.** A ticket that adds work to the live process (FB-05, HU-01,
  HU-07) or drawing to the browser (HU-11 onward) runs `e2e/audio.spec.ts` and says so in the
  commit. Nothing new runs on the render thread except HU-07, under the real-time rules.
- **No new runtime dependency in `ui/`** without a line in the ADR saying why the platform
  was not enough, and `npm run licenses` passing.
- **Wire types** change in most tickets: regenerate the schema and the UI types, and
  re-record the UI fixtures, in the same commit. A new setting changes
  `schemas/config.schema.json` and `config/defaults.toml`: regenerate those too.
- **ADRs** continue from the numbers the transitions plan reserved. Suggested: 0027 transition
  records and feedback; 0028 track visuals: waveform, detail, artwork; 0029 decision trace and
  steering (amends 0015); 0030 the host UI: two surfaces, drawing, time (amends 0018).
- **Record as you go** in `docs/acceptance/m9.md`: what each ticket measured.

## 7. Tickets

Sizes: S is under a day, M one to two days, L three to five. FB tickets build the feedback
loop; HU tickets build the host UI.

### A. Feedback loop

#### FB-01 · Every transition has an id and a record · M

**Why.** A rating is useless unless it is tied to exactly what the DJ did and which build did
it. Today a transition is only "the one from A to B".

**Do.**
- **Id.** `"<session_id>:<n>"`, `n` counting the session's transitions in play order from 1
  (a resumed session continues the count from its saved history). Planned transitions carry
  the id they will have; their content may still change, so each also has a `recipe`: a short
  hash of the fields of its `TransitionSpec`. `(id, recipe)` identifies what is shown or rated.
- **Status.** `TransitionView` gains `id`, `recipe`, `pivot_s` and `end_s`. `StatusView` gains
  `last_transition`: the most recently finished one, with its rating if any (FB-02).
- **Build stamp.** A `build.rs` in `dj-cli` embeds the git commit (and `-dirty`), falling back
  to the crate version outside a checkout. It must work in a git worktree, where `.git` is a
  file, not a directory. New `dj_planner::PLANNER_VERSION`, bumped when
  planning, templates, prediction or compile change what is played (say so in the doc
  comment). `dj --version` prints both.
- **Record.** When a transition starts sounding, the control loop appends one line to
  `transitions.jsonl` in the state directory:
  - `id`, `recipe`, wall-clock time (UTC), `session_id`;
  - `from` and `to`: track id, file name, title, artist, BPM, key and its confidence;
  - `spec` (the whole `TransitionSpec`) and the placed times (`start_s`, `pivot_s`,
    `outgoing_end_s`, `end_s`);
  - the exit and entry mix points as the mix map describes them (bar, level before and after,
    drums, pitched, inside a fade-out), and each song's position as a share of its length;
  - `cost` and its parts, and the shortlist it was chosen from (HU-04 adds both; until then
    the total cost only);
  - `situation`: what the planner was looking at, so the choice can be made again later
    (FB-07): the songs already played, the position in the set, the outgoing song's pitch
    shift and the time from which it was free;
  - `predicted` hole and jump;
  - `cause`: `planned`, `skip`, `sooner`, `request` (a `play_next` or `play_soon` target),
    `nudge` (HU-06), `dead_air`; and whether it was cut short;
  - `style` (null until TR-13);
  - `build`: commit, `PLANNER_VERSION`, analyzer version, beat tracker and key detector ids,
    the analysis config fingerprint, and a digest of the planner config;
  - `timeline`: the two clips of the compiled timeline (warp anchors and lanes) and the master
    lanes, enough to render the transition again exactly as it was played.
- Writing must never block the control loop for long or fail a set: a write error is logged
  and counted, and the set plays on.
- `docs/api.md`: the id, the new status fields, the file and its fields.

**Done when.** A `dj-server` test runs a session through three transitions and reads three
valid records whose ids match the status; a resumed session continues the numbering; the
schema golden file and the UI types are regenerated; the UI fixtures are re-recorded.

**Touches.** `crates/dj-server/src/{session.rs,api.rs}`, `crates/dj-cli/src/play.rs`,
`crates/dj-cli/build.rs` (new), `crates/dj-planner/src/lib.rs`, `schemas/api.schema.json`,
`ui/src/api/types.gen.ts`, `ui/src/test/fixtures/`.

#### FB-02 · The feedback API · M

**Do.**
- New config section `feedback` in `dj_core::config` (documented, validated, in the schema and
  `config/defaults.toml`): `window_s` (how long after a transition ends it can still be rated;
  default 180), `rateable` (how many of the latest transitions can be rated; default 2).
- Reasons as two enums in `dj-core` (plan section 3.3), in the API schema.
- `POST /v1/feedback`: `{"transition": "<id>", "verdict": "up" | "down", "reasons": [...],
  "note": "...", "rater": {"kind": "host"}, "request_id": "..."}`. Answers like a command
  (`accepted`, `message`).
  - Accepted for the running transition and the latest `rateable` finished ones of this
    session, within `window_s` of their end (D1: live only). Otherwise refused with the reason
    ("too late to rate", "no such transition").
  - Reasons must belong to the verdict's list; unknown ones are refused, not dropped. `note` is
    optional, at most 280 characters, stored as given and never interpreted.
  - `rater.kind` is `host`. `guest` is refused with "guest ratings are not enabled" until the
    guest page exists (section 3.5).
  - The same Host and Origin rules as every other write (ADR 0019).
- Appends to `feedback.jsonl`: time, transition id and recipe, verdict, reasons, note, rater,
  caller. A second rating of the same transition by the same rater is appended too; the
  latest counts.
- The status's `transition` and `last_transition` carry `rating` (verdict and reasons, or
  null) and `rateable_until_s`, so every open console agrees.
- On start, ratings of the current session are read back, so a restart with `--resume` still
  shows them.

**Done when.** API tests cover: accept, replace, refuse (late, unknown id, wrong reason for
the verdict, over-long note, guest), survive a restart; the schema golden file and UI types
are regenerated; `docs/api.md` documents it.

**Touches.** `crates/dj-core/src/config/` (new `feedback.rs`), `crates/dj-server/src/api.rs`,
`crates/dj-cli/src/play.rs`, `schemas/`, `config/defaults.toml`, `docs/api.md`.

#### FB-03 · Rate from today's console · M

The owner is listening now: ratings should start before the new UI exists. HU-18 carries this
over to the new control screen.

**Do.**
- In the Transition panel of the current console: while a transition runs and until it can no
  longer be rated, a card "How was that?" with thumbs up and thumbs down. One tap records the
  verdict at once (no confirm step). The reason chips for that verdict then appear: six
  first, in an order fixed per technique in the labels file, "more" for the rest, each a
  toggle that updates the rating. The card shows what was rated ("Echo out into Song B")
  and can be changed until the window closes; then it shows the saved rating until the next
  transition.
- Keyboard: `G` good, `B` bad, `1` to `6` toggle the visible reasons, when no text field has
  focus. Shown as hints on the controls.
- A rating must never be lost silently: on a refused or failed request the card says so and
  keeps the choice for a retry.
- The card never interrupts: it takes no focus, covers nothing, and goes when its window
  closes. Once saved it says what the rating feeds ("Saved: 14 rated this set"), not "thanks".
- Reason labels in plain words, in one file next to `templates.ts`.
- Mock mode and the recording script cover it: the recording rates one transition up and one
  down with reasons.

**Done when.** Component tests on re-recorded fixtures (verdict, reasons, change, refusal,
window closed); the end-to-end test rates a transition and reads it back from
`feedback.jsonl`; the axe check passes; screenshots of the card in each state are written and
`docs/ui/visual-checklist.md` gains its items.

**Touches.** `ui/src/screens/now/`, `ui/src/api/client.ts`, `ui/scripts/record-status.mjs`,
`ui/e2e/console.spec.ts`.

#### FB-04 · Signals nobody has to tap · S

**Do.** Append to `signals.jsonl`, each with the time, the id of the transition last finished,
the track heard and its position as a share of its length:
- `skip` and `sooner` (and the id of the transition the skip causes; FB-01 marks that one's
  `cause`), `skip_during_transition`;
- `request` (`play_next`, `play_soon`) with the track asked for;
- `stop`, and `folder_changed`;
- from HU-06: `veto`, `take`, `technique`.
- A skip within 30 s of a transition's end is flagged `soon_after_transition`: it may be about
  the transition or the song, and the report counts it separately.

**Done when.** A `dj-server` test issues each command and reads the expected lines.

#### FB-05 · Measure every transition that was played · M

**Why.** The report must compare the host's verdict with what was actually played, not with
what the planner predicted.

**Do.**
- `dj-audit`: a function that scores one transition from a timeline excerpt (the record's
  `timeline`, FB-01) and the two tracks' audio: render the mix and each song alone around the
  transition with `dj_engine::render_range`, then `metrics::score`. Refactor `run::audit` to
  use it, so there is one definition.
- The live process runs it after each transition has ended (and its tail has passed) on a
  background thread at background priority, one at a time. It keeps its own handles on the
  two tracks' loaded audio from the moment the transition starts (they are `Arc`s), so
  nothing is decoded again, and lets go of them when it is done. It appends a `measured` line
  (the scorecard, and the measured loudness curve of the mix on a 0.1 s grid) to
  `transitions.jsonl`. About 3 minutes of audio are rendered per transition (the mix and each
  song alone); the audit does that in a few seconds on one core.
- Audio first: the thread is never waited on by the control loop; if the engine reports an
  underrun while it runs, it stops measuring for the session and says so in the log and in
  `signals.jsonl`. Add the check to `e2e/audio.spec.ts`'s comparison (a run with measuring
  must not be worse than one without).
- `dj feedback measure` does the same offline for records that lack a `measured` line (a
  crash, or the stop above).

**Done when.** On the fixture set, live measurements equal `dj audit`'s for the same
transitions within 0.2 LU and 0.2 dB; the soak (`dj soak`) runs with measuring on and stays
clean.

**Touches.** `crates/dj-audit/src/run.rs`, `crates/dj-cli/src/play.rs`, new
`crates/dj-cli/src/feedback.rs`.

#### FB-06 · The report · M

**Do.** `dj feedback report [--state-dir DIR] [--out DIR]` reads the three files and writes
`report.html` and `summary.json` (aggregates only, no names):
- **Headline:** transitions played, rated (coverage), approval with its 95 % Wilson interval.
- **Over time:** approval per build (commit and `PLANNER_VERSION`), oldest first, each with its
  interval and count; "not enough ratings to compare" under 30 ratings a build.
- **By technique, by cause** (planned, skip, request, nudge), **by tempo relation and key
  relation** of the pair: counts, approval, interval.
- **Reasons:** counts for down and for up; for each down reason, the measurement it points at
  (section 3.2) and how often that measurement had passed its gate.
- **Measurements against verdicts:** for every scorecard value, measured and predicted, its
  distribution among ups and among downs, and how well it separates them (area under the ROC
  curve, with the count). This is how a new gate or cost weight is justified.
- **Agreement:** how often the scorecard's verdict (every gate met, or not) matches the
  thumb. This one number says how far the automatic judge can be trusted.
- **Blind spots:** thumbs down with every gate passed. **False alarms:** thumbs up with a
  gate failed. Each listed with its id, reasons, recipe and measurements. These two lists are
  the work queue.
- **Signals:** skips soon after a transition, vetoes and takes per technique and per song.
- The HTML follows the audit report's style (`dj-audit/src/report.rs`); it names songs and
  stays out of the repository. `summary.json` may be recorded.

**Done when.** A committed sample log built from the fixture set (synthetic ratings) produces
a report whose numbers a test checks, including the Wilson interval against known values; the
command is in `AGENTS.md` and `docs/acceptance/m9.md` explains how to read the report.

**Touches.** `crates/dj-cli/src/feedback.rs`, `crates/dj-audit/src/report.rs` (shared HTML
helpers), `AGENTS.md`.

#### FB-07 · The benchmark: replay rated transitions on a new build · L

**Why.** Approval of future sets is the proof, but it arrives slowly. The benchmark says
within minutes whether a change moved the cases the host already judged.

**Do.** `dj feedback replay [--state-dir DIR] <music dir> [--out DIR]`:
- For each rated transition whose two tracks are in the library: rebuild the situation from
  its record (the outgoing track, where it became free, its pitch, the incoming track) and ask
  the current planner for its transition between the same two songs. For ratings with
  `wrong_song` or `great_song`, also let the planner choose the song.
- Classify:
  - **same recipe** (technique, exit bar, entry bar and length equal): the verdict stands;
  - **changed:** render and score the new recipe (FB-05's function) and compare it with the
    record's `measured` line on the measurements its reasons point at (section 3.2).
- Report, per build pair (the record's build against this one):
  - thumbs down: unchanged (still open); changed and the reason's measurement improved;
    changed with no measurable link (needs ears);
  - thumbs up: unchanged (kept); changed and no worse on any gate; changed and worse (a
    regression risk);
  - one **benchmark score**: (downs changed and improved + ups kept or no worse) / rated
    cases, with the counts.
- Write a clip of every changed case (old recipe from the record's timeline, new recipe) to
  the output folder, for whoever wants to listen. The owner rates live only (D1); these clips
  are for the developer.
- `summary.json` carries the aggregate only.

**Done when.** A test with a synthetic log on the fixture songs classifies a kept case, an
improved case and a regressed case correctly. `AGENTS.md` gains the rule: a change to
`dj-planner` (templates, prediction, compile, sequence) is committed with the benchmark's
aggregate before and after in its message or in `docs/acceptance/m9.md`, when a feedback log
is available (`DJ_FEEDBACK_HOME`, like `DJ_EVAL_MUSIC`; never a default).

**Touches.** `crates/dj-cli/src/feedback.rs`, `crates/dj-planner/src/sequence.rs` (rebuild a
situation from a record), `scripts/` (a wrapper beside `eval-real`).

#### FB-08 · Session numbers on the control screen · S

**Do.** `GET /v1/feedback/summary`: this session's transitions, rated count, ups and downs,
and the same for all sessions in the state directory. The console's Health view (HU-18 in the
new UI) shows it: "rated 14 of 22 · 10 up, 4 down". No intervals here; that is the report's
job.

**Done when.** API and component tests.

### B. Data the screens need

None of these changes what is played. They have no order among themselves.

#### HU-01 · Waveform data · M

**Why.** Nothing drawable is computed today.

**Do.**
- `dj-core`: a `Waveform`: sample rate, `frames_per_point`, and lanes. Each lane has a kind
  (`Low`, `Mid`, `High`; later `Drums`, `Bass`, `Vocals`, `Other`) and one byte per point: the
  peak of that lane's signal over the point, stored as `round(255 · sqrt(min(peak, 1)))`.
- The three bands are split at the mixer EQ's own crossovers (`engine.eq.low_mid_hz`,
  `engine.eq.mid_high_hz`), so a lane is exactly what that EQ band controls: when the DJ cuts
  the bass, the LOW lane is what goes.
- New config section `visuals` in `dj_core::config` (it does not key the analysis cache):
  `frames_per_point`, default 256 (172 points a second at 44.1 kHz; a 4-minute song is about
  41 000 points a lane, 124 KB for three lanes). A waveform's own key is its version, this
  value and the crossovers.
- Compute it where the audio is already decoded, so nothing is decoded twice and nothing is
  analysed again:
  - in the analysis worker, for a song being analysed;
  - on the live loader thread, for a song loaded to play whose current waveform is missing.
- Store it in the library, in a new table `waveforms (track_id, key, data)`. A set never
  waits for a waveform.
- `GET /v1/tracks/{id}/waveform`: a binary body (magic, version, sample rate, frames per
  point, point count, lane count, lane kinds, then lane after lane), documented byte by byte
  in `docs/api.md`. `404` with a message while it does not exist. With `?v=<key>` it is
  cached for good (`immutable`).
- The API serves it without going through the control loop: it reads the library file through
  its own read-only connection, off the async thread (the library is already in WAL mode).
  ADR 0028 records this, and that it does not change ADR 0016's rule for commands.

**Done when.**
- Unit tests on synthetic audio: a kick below the low crossover fills only the LOW lane; a
  hi-hat only HIGH; silence is all zeros; the byte layout matches a committed golden file.
- The worker stores a waveform for every fixture; a library analysed before this change gets
  its waveforms from the loader without any analysis being redone (a test checks the analyses
  are untouched).
- An API test fetches one and parses it. The time per song is recorded in
  `docs/acceptance/m9.md`. The audio check passes with the loader computing waveforms.

**Touches.** `crates/dj-core/src/` (type, `config/visuals.rs`), `crates/dj-analysis/src/`
(new `waveform.rs`), `crates/dj-library/src/lib.rs`, `crates/dj-cli/src/{analyze.rs,library.rs}`,
`crates/dj-server/src/api.rs`.

#### HU-02 · Track detail · S

**Do.** `GET /v1/tracks/{id}` returns a `TrackDetailView`:
- everything `/v1/library` says about the track;
- the audible start and end; key confidence; capability and the reason for it; integrated
  and body loudness;
- `beats` (times in seconds), `beats_per_bar`, `bars` (each bar's number and the time of its
  first beat), `phrase_starts`;
- `sections` (start, end, role, first bar, bars) and cues;
- the mix map: intro kind, where drums start, the ending, and every mix point with what the
  map says about it;
- `overview`: the song's shape from the 100 ms loudness blocks the analysis already holds,
  as bytes over a stated range, with its hop. No new computation. Empty when the analysis has
  none;
- `waveform` (its key and lane kinds, or null), `art` (whether HU-03 finds any), `stems`
  (false until TR-07).

Served like HU-01, off the control loop. `404` for an unknown id.

**Done when.** API tests compare beats, bars and sections with the fixtures' ground truth;
the schema golden file and the UI types are regenerated; `docs/api.md` documents it.

#### HU-03 · Artwork · S

**Do.**
- `dj-analysis` (beside the tag reader in `decode.rs`): the picture embedded in the file
  (front cover first); otherwise an image beside the track named `cover`, `folder` or `front`
  (`.jpg`, `.jpeg`, `.png`, any case).
- `GET /v1/tracks/{id}/art` returns the bytes. Only JPEG and PNG, decided by the bytes' own
  signature, not by the tag's claim; anything else is `404`. Sent with
  `X-Content-Type-Options: nosniff`. (A cover is a file from outside; it must never be served
  as something a browser would run.)
- Read on request, off the async thread, never through the control loop. The path comes from
  the library, never from the request. Limits in `visuals`: `max_art_bytes` (default 8 MiB;
  larger is `404`) and `art_cache_bytes` (default 64 MiB held in memory).
- `scripts/make-mp3-fixtures` gives one committed MP3 fixture a small generated cover and
  leaves the others without.
- UI: an `Artwork` component: the picture, or a generated tile in the hue of the song's key
  on the Camelot wheel, showing the Camelot code. The same song always gets the same tile.

**Done when.** A decode test reads the fixture's cover; API tests cover: has art, has none,
too large, wrong type; a component test covers the tile.

#### HU-04 · The decision trace · L

**Why.** The reveal (D8), steering (D9) and the feedback report all need to know why the DJ
chose what it chose. Today the reasons are added into one number and forgotten.

**Do.**
- `dj-planner`: `CostParts`, naming every term that goes into a step's cost today:
  - `technique` (the template's base cost, the length preference, the pitch-shift penalty);
  - `key` (`harmony`); `moment` (`cue_cost`); `overlap` (`body_cost`); `level` (`level_cost`);
  - `predicted_hole` and `predicted_jump` (`predicted_cost`, split in two);
  - `tempo` and `energy` (`context_cost`).

  `Choice` and `Step` carry it. The parts sum to the cost within 1e-9; a test checks this for
  every pair of every fixture set.
- `Planner::next` also returns a `Shortlist`: the songs it compared for the next slot (depth
  0 of the beam), the best `planner.sequencing.shortlist` of them by step cost (new setting,
  default 6). Each entry has its whole `Step` (technique, mix points, parts) and `path_cost`:
  the cheapest look-ahead path through it that survived the beam, if any. The chosen entry is
  flagged with its rank by step cost, so a screen can say honestly when what follows, not the
  step itself, decided.
- `Planner::techniques(state, to)`: for one pair, the cheapest feasible option of each
  technique, with parts. Called for the next transition only, never inside the search (the
  search prunes options that cannot win; that must stay).
- A forced song (request, skip target, take) has a trace with its cause and no shortlist; its
  technique list is still available.
- The session keeps the trace with the planned step and drops it when the step changes.

**Done when.**
- The sum test; a test that the shortlist contains the chosen song and is the same on a
  second run with the same inputs.
- Nothing planned changes: the example timeline golden file and the M3 and M8 acceptance
  records are untouched.
- Planning time on a 100-song library is measured before and after, recorded in the
  acceptance record, and stays under `SLOW_PLAN` (100 ms).

**Touches.** `crates/dj-planner/src/{templates.rs,sequence.rs,lib.rs}`,
`crates/dj-core/src/config/` (the setting), `crates/dj-server/src/session.rs`.

#### HU-05 · Transition detail: alignment, the mixer's moves, the predicted level · M

**Do.** `GET /v1/transitions/{id}` for the running transition, the planned ones the status
lists, and the latest finished ones that can still be rated. It returns a
`TransitionDetailView`:
- what the status says (id, recipe, technique, songs, times), the whole `spec`, the `cause`;
- `trace` (HU-04): parts, shortlist, techniques;
- `decks`, one for each of the two songs:
  - `warp`: output seconds against song seconds, thinned to the points where the slope
    changes (a passage at constant tempo is two points);
  - `lanes`: each automation lane the clip has (fader, the three EQ bands, the filters, echo
    send and feedback) as points in output seconds, and the constant trim;
  - native BPM, BPM as played at the pivot, pitch shift;
- `points`: the exit and entry mix points with what the mix map says about them (bar,
  section, levels before and after, drums, inside a fade-out);
- `prediction`: on a 0.1 s grid from a stated start, the predicted loudness of the mix and
  of each song alone; the predicted hole and jump with their limits from the config. Null
  when the planner could not predict.
- `measured`: null until FB-05 has scored it; then the scorecard and the measured curve.

How:
- `predict.rs` returns its curves along with the hole and the jump (today it computes and
  drops them). The numbers do not change.
- The control loop builds a detail only when the plan changes (a new revision), never per
  tick, and hands it to the API as it hands the status. The status itself gains nothing here.

**Done when.**
- API tests on the fixture set: for a synced blend, each song's beats mapped through the
  served `warp` land within 1 ms of each other; the served lanes equal the timeline's; the
  served hole and jump equal `PlacedTransition::predicted`.
- The schema golden file and the UI types are regenerated; `docs/api.md` documents it.

**Touches.** `crates/dj-planner/src/{predict.rs,compile.rs}`,
`crates/dj-server/src/{session.rs,api.rs}`.

#### HU-06 · Steering: take, veto, technique · L

**Do.** Three commands on `POST /v1/commands`, each answered in plain words with a time, as
Skip is ("Song C next: echo out in 1:12, at bar 81"):
- **`take`** `{track}`: that song is mixed in next. Planned like `play_next`, but recorded as
  the host choosing from the shortlist: the transition's `cause` is `nudge`, and a `take`
  signal keeps what the DJ's own pick was and where the taken song ranked.
- **`veto`** `{track}` (default: the planned next song): it is not played next, and the DJ
  leaves it out of its own choices for the next `planner.requests.veto_songs` songs (new
  setting, default 8). A request for it still plays it. Refused once its transition has
  started ("already mixing; use Skip").
- **`technique`** `{template}`: the next transition uses this technique, if the pair allows
  it (it must be in the trace's technique list). It holds for that one transition, through
  replans, until it starts or the next song changes. Otherwise refused, with the reason.

Rules:
- The DJ still chooses every time and every mix point (D9). A command that arrives too late
  for the planned moment moves the mix to the next good one, as requests do today. Never a
  cut, never dead air: ADR 0015's rules hold.
- Planning stays deterministic: the vetoes and the forced technique are inputs to the plan,
  kept in the session state and in `session.json`, so `--resume` keeps them.
- Each command writes its signal (FB-04) and appears in `commands.jsonl` like any other.
- ADR 0029 (amends 0015); `docs/api.md`.

**Done when.**
- Planner tests, including the existing request properties extended: a vetoed song is not
  chosen inside its window; a forced technique is used or refused, never silently replaced.
- Session tests: each command is acknowledged, the status shows the new plan, a replan keeps
  it, a restart with `--resume` keeps it.
- `dj soak` presses the three commands at random along with Skip and stays clean.

**Touches.** `crates/dj-planner/src/sequence.rs`, `crates/dj-server/src/{session.rs,api.rs}`,
`crates/dj-cli/src/{play.rs,soak.rs}`, `crates/dj-core/src/config/`.

#### HU-07 · What is heard, and how loud · M

**Why.** The status describes what has been rendered, up to 0.2 s before it is heard. A
waveform drawn from it would run ahead of the music. And the display has no level to show.

**Do.**
- The status gains `heard_s`: the output time leaving the device now (frames played, less
  the device's own reported latency where CoreAudio gives one). `playing` gains `rate`: song
  seconds per output second now. `docs/api.md` says which time each field describes. (Or
  publish the whole status as of the heard time: the executor's choice, recorded in ADR 0030.
  Either way one documented field says which time a status describes.)
- The engine measures its own output: momentary loudness (K-weighted, 400 ms, the same
  definition as the analysis and the audit) and sample peak, published once per status period
  like the limiter's reduction, stamped with the output time they describe. In the status as
  `metrics.output_lufs` and `metrics.output_peak_db`, and on `/v1/metrics`.
- This is the only work this plan adds to the render path. It follows the real-time rules:
  no allocation, no locks, atomics only; the no-allocation test covers it.

**Done when.**
- An engine test: a −20 dBFS sine reads within 0.2 LU of what the analysis meter says for the
  same signal.
- The no-allocation test passes; the M2 speed bound holds.
- A live test on the mock device: `heard_s` never exceeds `now_s`, and trails it by no more
  than the ring's size plus the latency.

**Touches.** `crates/dj-engine/src/{live.rs,engine.rs,output.rs}`,
`crates/dj-server/src/{session.rs,api.rs}`.

### C. Foundations of the new UI

#### HU-08 · Design language, and mock-ups the owner can look at · M

**Do.**
- ADR 0030 (amends 0018): two surfaces; the scenes; the encodings of section 4.6; own
  drawing code; no bundled font; no new runtime dependency.
- Tokens: the lane colours, the display's type scale, the motion values. The display is dark
  only; the control screen keeps both themes.
- Token tests (beside `tokens.test.ts`): contrast as in 4.6; every pair of lane colours apart
  under simulated protanopia and deuteranopia, with the measure and the threshold written in
  the test.
- New pieces in the kit: `Readout` (label, value, unit; tabular; rolls to a new value),
  `Tile` (artwork or generated), `PartsBar` (a score split into its named parts), `Chip`,
  `KeyHint`, a `Card` that opens in place, lane labels.
- **Mock-ups:** kit pages for every display scene (Solo; Reveal at each of its five steps;
  Mix; Settle; Idle; Analysing; Connection lost) and for the control screen, at 1920 × 1080
  and 1280 × 720. Static, laid out as in 4.4 and 4.5, filled from the recorded fixtures, with
  the waveforms drawn once from fixture peaks. The end-to-end run writes a screenshot of each.
- Look at every screenshot yourself and fix what is plainly wrong (overlap, clipping, text
  under the minimum size, anything outside the safe area) before the stop below.

**Done when.** The tests pass, the screenshots exist, `docs/ui/visual-checklist.md` lists
what eyes must judge, and the owner has answered the stop in section 8.

**Touches.** `ui/src/design/`, `docs/adr/`, `docs/ui/visual-checklist.md`.

#### HU-09 · Two surfaces · M

**Do.**
- Routes: the control screen at `#/` (with its views), the display at `#/display`. The
  display route draws none of the control shell.
- **Open display** on the control screen opens it as its own named window, same origin (a
  relative URL), so a second press brings the same window forward. Until it is fullscreen the
  display says "drag me to the TV, then press F"; `F` or a click goes fullscreen.
- In Chrome and Edge, where `getScreenDetails` exists and the host allows it, the button
  becomes "Open on <screen name>" and places the display fullscreen on the other screen.
  Detected at run time; absence or refusal falls back to the manual way without an error.
- The display: hides the pointer after 3 s without movement; holds a screen wake lock while
  a set plays and takes it again when it becomes visible; has its own connection to the
  engine and keeps running when the control window closes.
- A `BroadcastChannel` between the two carries only things the engine does not know:
  presence (so the control screen can say "display: open, fullscreen, 1920 × 1080"),
  "identify" (the display shows a large label for 3 s), the sync offset and the calm switch
  (both kept in `localStorage`). Engine state never travels this way.
- `localhost` and `127.0.0.1` are different origins: the channel only works when the display
  was opened from the control screen. The display must still work without it, on defaults.

**Done when.** Component tests (routes; the presence protocol on a fake channel); an
end-to-end test opens the display from the control page, sees it connect, identifies it,
closes the control page and sees the display still advance; the axe check passes on both.

#### HU-10 · A steady clock · S

**Do.** A pure module that turns statuses (ten a second, arriving up to tens of milliseconds
late) into the heard output time at any instant:
- Each status gives an offset, `heard_s` minus its arrival time. A status can be late, never
  early, so the true offset is the largest seen lately: keep the maximum over 5 s.
- Move the clock toward it by changing speed by at most 1 %, never by jumping, unless it is
  more than 250 ms away (a new session, a resume, a stall): then jump.
- No status for 1.5 s: the clock stops, as today. The display shows "connection lost" after
  3 s.
- The display subtracts its sync offset (HU-09) for the TV's own delay.
- A song's position is its warp map at that time during a transition (HU-05), and
  `position_s + (t − now_s) · rate` outside one (HU-07).

**Done when.** Unit tests with a fake time source: statuses arriving 0 to 80 ms late give a
clock within 10 ms of the truth after 2 s, never running backwards; a new session jumps; a
stall freezes; a recorded session replays cleanly.

#### HU-11 · The waveform renderer · L

The core of the display. One module with no React in it; scenes own it and call `draw(t)`.

**Do.**
- **Input:** one or two decks. Each has a waveform (HU-01), a detail (HU-02), a time map
  (output seconds to song seconds: a straight line when the song plays alone, the warp of
  HU-05 in a transition) and lane gains over time (1 alone; from the automation lanes in a
  transition).
- **Draws,** for output time `t` at the playhead: the lanes, stacked and labelled; beat
  ticks, bar lines with their numbers, flags at section and phrase starts and at mix points;
  what has passed the playhead dimmed.
- **Mapping:** `x = playhead_x + (t_out − t) · pixels_per_second`, and song time through the
  time map one warp segment at a time, so a stretched song is drawn stretched and two synced
  songs share their beat lines by construction.
- **Cost rules:** whole-pixel coordinates; the waveform on an opaque canvas, the playhead and
  markers on a second one above; no text and no shadows in the per-frame path (labels are
  DOM, updated at most ten times a second); only the visible window is drawn, from strips
  rendered ahead and kept for at most 60 s of each deck at the current scale. Memory stays
  bounded at 3840 × 2160.
- The device pixel ratio and resizing are handled. The frame loop stops when the page is
  hidden.
- **Overview** (a second, simple component, used on both screens): the whole song's shape
  from `overview`, section names, mix points, the playhead, the played part. It redraws when
  the second changes. Moving the pointer over it reports the bar, section and level there.
- **Measured:** each draw is timed; a rolling p95 is readable by tests (HU-21).

**Done when.**
- Unit tests of the mapping and of "what is visible at `t`".
- A Playwright test draws fixed times on fixture data and checks pixels: a known beat's line
  is within 1 px of the playhead at that beat's time; in a synced blend the two decks' beat
  lines share their x.
- A kit page scrolls a deck on fixture data from a fake clock; the draw time's p95 at
  1920 × 1080 and 3840 × 2160 on this Mac is in the acceptance record.

**Touches.** `ui/src/waveform/` (new), `ui/src/design/Kit.tsx`.

### D. The display

#### HU-12 · The director: which scene, and when · M

**Do.**
- A pure function from the status, the next transition's detail and the clock's time to
  `{ scene, step, progress, cause }`, following section 4.4: Solo; Reveal from 40 s before a
  transition's `start_s`, with its steps and their shortening; Mix from `start_s` to `end_s`;
  Settle for 10 s; the other scenes from the library's state and the connection.
- A plan change during the reveal is seen as a new `(id, recipe)` and restarts it from Lock.
- All timing constants in one file.
- The display shell: one scene mounted at a time; elements shared by two scenes move between
  them (`--motion-scene`); the safe area and type scale of 4.6; the veil for a lost
  connection.
- It fetches and keeps the detail, waveform and artwork of the song heard and of the next
  one as soon as the plan names it, so the reveal never waits. If something is still missing
  when a step needs it, that step is left out, not shown empty.
- The scenes Idle, Analysing and Stopped.

**Done when.** Unit tests replay recorded fixture sessions through the director and check
the scene sequence for: a normal transition, a skip, a "sooner", a request, a steering
command during the reveal, and a stay too short for the full reveal. The end-to-end test
watches the display go Solo, Reveal, Mix, Settle, Solo on the fixture set and writes a
screenshot at each.

#### HU-13 · Solo · M

**Do.** Section 4.4's Solo: the zoomed waveform (HU-11) as the hero; the overview with
section names and the mix-out mark; artwork, title, artist; BPM as played, key; the big
number (time to the next mix; "last song" when there is none); the small output level.

**Done when.** Component tests on fixtures (readouts, units, `—` for unknown values);
screenshots at both sizes; the checklist gains its items.

#### HU-14 · Mix · L

**Do.** Section 4.4's Mix:
- Two decks in output time on one grid, the leaving song above; each with its title, native
  and played BPM, stretch, pitch shift.
- Lane heights follow the mixer: the fader times that band's EQ gain, from the detail's
  lanes at the clock's time.
- The curves of the controls this technique moves, each with a dot at now and its value;
  controls that do not move are not drawn.
- The level panel: the predicted curve, the limits, and the measured output level (HU-07)
  drawing its trail over the prediction, both placed in heard time.
- The header: the technique in plain words, "bar 5 of 16", the cause when it is not the DJ's
  own choice.
- Techniques with no overlap (a cut, an echo out) still read well: one deck ends, the echo's
  curve shows, the other begins.

**Done when.** Component tests for each technique in the fixture set (which curves appear,
the bar counter, lane heights at known times); screenshots for a bass-swap blend, an echo
out, a cut and a tempo-ramp blend; the checklist gains its items.

#### HU-15 · Reveal · L

**Do.** Section 4.4's Reveal, step by step, from the trace (HU-04) and the detail (HU-05):
- Candidates: tiles with totals and `PartsBar`s, ordered by step cost, labelled "lower is
  better".
- Lock: the chosen tile moves and grows into the incoming deck's header; "chosen for what
  follows" when its rank by step cost was not first.
- Align: the incoming waveform at its own tempo at the entry point, then eased onto the
  timeline's warp until the grids meet; the stretch, pitch, exit and entry readouts.
- Plan: the technique, its curves, the predicted level with numbers against limits.
- Hold: the countdown in bars.
- Shortened and restarted as the director says; `REQUEST`, `SKIP` and `HOST PICK` labelled.
- With reduced motion or the calm switch: each step's final frame, cross-faded.

**Done when.** Component tests per step and per cause; a test that the Align step's last
frame equals the Mix scene's first for the same data (the reveal ends on the truth);
screenshots of every step; the checklist gains its items.

#### HU-16 · Settle · S

**Do.** The arriving deck moves up into the Solo position; the result line shows the
technique, its length and, when the `measured` data arrives in time, the measured hole and
beat offset with "pass" or "miss" in words. Without measurements it shows the technique
only. Then Solo.

**Done when.** Component tests with and without measurements; a screenshot.

### E. The control screen

#### HU-17 · Now, next and steering · L

**Do.** Section 4.5, replacing today's Now view in one commit:
- The Now strip, with the overview and its pointer inspection.
- The Next card: the pick, when and where it leaves and enters, the technique in plain words
  (`templates.ts`), and the line of why. The why is built from the trace's parts by rules
  kept in one file: the two parts that helped most, and the one that hurt most when it is
  above a small share of the total ("same key · 2 BPM apart · level drops 2 LU").
- The shortlist with **Take**; **Not this one**; **Technique** with each technique's score;
  Skip and its pending state as today.
- Every press shows its pressed state at once and the engine's answer in words when it
  arrives; a refusal says why.
- Keys on every action, a `?` sheet, nothing fires while a text field has focus.
- Room is left in the foot for the style slider (TR-13).

**Done when.** Component tests on re-recorded fixtures (the recording presses each steering
command once); the end-to-end test takes a shortlist song, vetoes one, changes a technique
and reads the three signals back; the axe check passes; screenshots of each state.

#### HU-18 · Rating, numbers and health in the new layout · M

**Do.**
- FB-03's rate card moves to its place in 4.5, unchanged in behaviour. Reasons are ordered
  by the technique just heard and by what this host has picked before (kept in
  `localStorage`).
- The foot shows FB-08's numbers and the display's state.
- The Health view shows what the status reports (underruns, ring, render times, limiter,
  output level, plan errors), each with its unit and a plain sentence when it is not fine.

**Done when.** Component and end-to-end tests carried over from FB-03 pass in the new
layout; screenshots.

#### HU-19 · Library: search, request, inspect · M

**Do.** Replace the placeholder:
- A search box (title, artist, file name) and a list that stays quick at 5 000 songs: only
  the rows in view are mounted (no library for it).
- A row: tile, title, artist, BPM, key, energy, what the planner may do with it. Sorting by
  any column.
- Actions: play next, play soon.
- Opening a row shows the song: overview with sections and mix points, the facts of its
  analysis, and in plain words why it is limited when it is ("no steady beat found: it will
  be mixed without beat-matching").
- `/` on the control screen focuses the search.

**Done when.** Component tests (search, sort, request; with 5 000 songs a test counts the
rows mounted); an end-to-end request from the library; screenshots.

#### HU-20 · The set log · S

**Do.** `GET /v1/transitions` lists this session's records: id, time, songs, technique,
cause, rating, and whether the measurements met every gate. A view shows them newest first;
a row opens what its record holds: the score's parts, the predicted and measured numbers,
and the measured level curve. Read only: rating stays live (D1).

**Done when.** API and component tests; a screenshot.

### F. Proof

#### HU-21 · Frame budget and audio · M

**Do.**
- A script runs a real (not headless) Chrome with the display and the control screen open on
  the fixture set through at least three transitions, at 1920 × 1080 and at 3840 × 2160, and
  reports the draw time and frame interval (median, p95, worst) per scene.
- Budget: frame interval p95 at most 20 ms and draw time p95 at most 4 ms at 1920 × 1080 on
  this Mac. Record both sizes in the acceptance record.
- `e2e/audio.spec.ts` gains a run with both pages open: no underruns, and the longest block
  render time no worse than without a browser, by the test's existing rule.
- `dj soak` once with both pages open.
- If the budget is missed, in this order: cap the display at 30 frames a second; draw the
  waveform layer at a pixel ratio of 1; move drawing to a worker (`OffscreenCanvas`) or to
  WebGL behind HU-11's interface. Record what was done in ADR 0030.
- Check that drawing stops when the display is hidden. What Chrome does with a window that
  is covered but not hidden is unknown: measure it, and write the answer down.

**Done when.** The numbers are in `docs/acceptance/m9.md`, the audio check passes, and the
checklist says what to confirm on the real TV and sound card.

#### HU-22 · Stems on screen · M (after TR-07)

**Do.**
- HU-01 gains the lanes `Drums`, `Bass`, `Vocals`, `Other`, computed in the separation job
  while the stems are in memory; the track detail says `stems: true`.
- The renderer draws four lanes (drums, bass, other, vocals, the order Traktor uses); the
  vocals colour appears for the first time.
- In Mix, lane heights follow the stem gains of the timeline (ADR 0025), so "vocals of one
  song over the drums of the other" is seen as exactly that.
- A song without stems keeps its three bands; each deck's lanes are labelled, so a mixed
  pair is not confusing.

**Done when.** Screenshots of Solo and Mix on fixture songs with stems; component tests for
a pair with and without.

#### HU-23 · Acceptance and hand-over · M

**Do.**
1. Finish `docs/acceptance/m9.md` (what each ticket measured), `docs/api.md`,
   `docs/ui/visual-checklist.md`, and `AGENTS.md` (the new commands, the layout, and the
   rules: the display shows no controls; feedback files never leave the state directory).
2. Go through the screenshot of every scene, step and card state against sections 4.4 to
   4.6 and fix what differs.
3. Run the whole acceptance: `cargo test --workspace`, the UI's tests and end-to-end tests,
   HU-21's script, the soak.
4. **Hand over.** Tell the owner how to run it on the TV, what to look at (the checklist),
   and that ratings and steering now feed the report and the benchmark.

**Done when.** Everything above holds and the owner has been asked to look.

## 8. Where the executor must stop and ask the owner

| When | What |
|---|---|
| FB-03 done | Not a question: tell the owner that rating works in the console, so the next set is rated |
| HU-08, before any scene is built | Show the mock-ups (how to open the kit, and where the screenshots are). Ask about colours, type sizes, density, the reveal's steps, and the display showing no rating or health. Change the tokens and section 4 first, then build |
| Wanting a bundled font | The usual font licence (OFL-1.1) is not on the allow list in `deny.toml` (ADR 0002). Adding it is the owner's call; the default is system fonts |
| HU-14 done | Ask the owner to watch one set on the real TV: is the picture in time with the sound (the sync offset), can it be read from across the room |
| HU-23 | The hand-over |

Everything else is the executor's call, recorded in an ADR.

## 9. Risks

| Risk | What is done about it |
|---|---|
| Few ratings, and mostly of bad transitions | One tap, keys, no interruption (FB-03); coverage shown beside approval; the report refuses to compare builds on too few ratings (FB-06) |
| A rating cannot be tied to what was played | Id, recipe hash, the timeline excerpt and the build in every record (FB-01) |
| Reasons that no measurement explains | That is the blind-spot list: it is the report's main output, not a failure (FB-06) |
| Tuning to noise | No automatic learning in this plan (D3); the benchmark compares the same cases before and after (FB-07) |
| Measuring live disturbs the audio | A background thread that the control loop never waits for, and that stops itself on an underrun (FB-05) |
| The display takes CPU or GPU the engine needs | A frame budget, the audio check with both pages open, and a fall-back order (HU-21) |
| Picture and sound out of step | Heard time from the engine (HU-07), a steady clock (HU-10), a sync offset the host sets, and a look on the real TV (section 8) |
| The reveal shows a plan that then changes | It restarts with the new values and names the cause (HU-12, HU-15) |
| The executor cannot see | Encodings as numbers and tests (4.6), mock-ups before scenes, a screenshot of every state, the owner's look twice (section 8) |
| Bands taken for stems | Lanes always labelled; the vocals colour unused until stems exist (4.6) |
| Flashing on a large screen | The rule in 4.6: no beat pulse, no element changing brightness more than three times a second |
| The trace slows planning | Measured before and after; technique lists only for the next transition (HU-04) |
| Song names leaking | Records, reports and real-music screenshots stay in the state directory or `target/` (section 6) |

## 10. Sources

Read on 2026-12-02. "Extract" means only search-result excerpts could be read.

DJ software:
- djay Pro manual: [waveforms](https://help.algoriddim.com/user-manual/djay-pro-mac/mixing/waveforms/understanding-the-waveform),
  [options](https://help.algoriddim.com/user-manual/djay-pro-mac/mixing/waveforms/waveform-options),
  [stem waveforms](https://help.algoriddim.com/user-manual/djay-pro-mac/performance-tools/stems/stem-waveforms)
- [rekordbox 7 manual](https://cdn.rekordbox.com/files/20260807093645/rekordbox7.2.18_manual_EN.pdf),
  [rekordbox stems FAQ](https://rekordbox.com/en/support/faq/stems-7/)
- Traktor Pro manual: [overview](https://docs.native-instruments.com/online-guides/traktor-pro-manual/en/traktor-overview),
  [preferences](https://docs.native-instruments.com/online-guides/traktor-pro-manual/en/preferences),
  [stems](https://docs.native-instruments.com/online-guides/traktor-play-user-guide/en/working-with-stems)
- Serato: [EQ-coloured waveforms](https://serato.com/latest/blog/18238/learn-eq-colored-waveforms);
  its support pages on the main waveform and stems (extract)
- [VirtualDJ waveform](https://virtualdj.com/manuals/virtualdj/interface/topsection/appcontrols/layout/waveform.html),
  [VirtualDJ stems](https://www.virtualdj.com/manuals/virtualdj/interface/stems2/index.html),
  [Mixxx interface](https://manual.mixxx.org/2.6/en/chapters/user_interface)
- Not verified: rekordbox's 3Band colours; any colour convention for stems.

Robinhood and instrument interfaces:
- [Google Design: Robinhood](https://design.google/library/robinhood-investing-material),
  [Spark](https://github.com/robinhood/spark), [Ticker](https://github.com/robinhood/ticker),
  [Robinhood on its identity](https://robinhood.com/us/en/newsroom/a-visual-identity-that-better-reflects-our-vision/),
  [confetti removed](https://www.cnbc.com/2021/03/31/robinhood-gets-rid-of-confetti-feature-amid-scrutiny-over-gamification.html) (extract)
- [Linear: how we redesigned the UI](https://linear.app/now/how-we-redesigned-the-linear-ui),
  [NN/g: progressive disclosure](https://www.nngroup.com/articles/progressive-disclosure/),
  [Rutter: numerals and tables](https://www.book.webtypography.net/Web-Typography_Numerals-and-tables.pdf),
  [Teenage Engineering interview](https://www.sfmoma.org/read/stay-curious-stay-naive-an-interview-with-teenage-engineering-jesper-kouthoofd/)
- Not verified: Robinhood haptics; Robinhood's colour values.

Feedback and measurement:
- [Google PAIR: feedback and control](https://pair.withgoogle.com/chapter/feedback-controls/),
  [Apple HIG: machine learning](https://developer.apple.com/design/human-interface-guidelines/machine-learning),
  [NN/g: user feedback](https://www.nngroup.com/articles/user-feedback/),
  [Netflix: thumbs](https://about.netflix.com/en/news/goodbye-stars-hello-thumbs)
- [Skips and thumbs on Pandora data](https://arxiv.org/abs/2406.04488)
- [Husain: evals](https://hamel.dev/blog/posts/evals/),
  [Anthropic: statistics for evals](https://www.anthropic.com/research/statistical-approach-to-model-evals),
  [Miller: ranking by ratings](https://www.evanmiller.org/how-not-to-sort-by-average-rating.html),
  [Brown, Cai, DasGupta: intervals for a proportion](https://projecteuclid.org/euclid.ss/1009213286) (extract)
- [Snow et al.: expert and non-expert labels](https://aclanthology.org/D08-1027.pdf),
  [Rotten Tomatoes: verified audience score](https://editorial.rottentomatoes.com/article/introducing-verified-audience-score/)
- The sample sizes in section 3.2 are this plan's arithmetic (Wilson interval; Lehr's rule at
  80 % power), not a source's.

The web platform and a screen across a room:
- [Window Management API](https://developer.mozilla.org/en-US/docs/Web/API/Window_Management_API),
  [support](https://caniuse.com/mdn-api_window_getscreendetails),
  [Fullscreen API](https://developer.mozilla.org/en-US/docs/Web/API/Fullscreen_API/Guide),
  [BroadcastChannel](https://developer.mozilla.org/en-US/docs/Web/API/Broadcast_Channel_API),
  [OffscreenCanvas](https://developer.mozilla.org/en-US/docs/Web/API/OffscreenCanvas),
  [optimising canvas](https://developer.mozilla.org/en-US/docs/Web/API/Canvas_API/Tutorial/Optimizing_canvas)
- Licences checked: [audiowaveform](https://github.com/bbc/audiowaveform) GPL-3.0,
  [peaks.js](https://github.com/bbc/peaks.js) LGPL-3.0,
  [waveform-data.js](https://github.com/bbc/waveform-data.js) LGPL-3.0 (none usable);
  [wavesurfer.js](https://github.com/katspaugh/wavesurfer.js) BSD-3-Clause (usable, not needed)
- [Apple: typography](https://developer.apple.com/design/human-interface-guidelines/typography),
  [Fire TV design guidelines](https://developer.amazon.com/docs/fire-tv/design-and-user-experience-guidelines.html),
  [WCAG 2.3.1: three flashes](https://www.w3.org/WAI/WCAG22/Understanding/three-flashes-or-below-threshold.html),
  [prefers-reduced-motion](https://developer.mozilla.org/en-US/docs/Web/CSS/@media/prefers-reduced-motion)
- Not found: any benchmark of Canvas 2D against WebGL for scrolling waveforms. HU-21 measures
  it here instead.

## 11. Not in this plan

- **A guest page** for rating or requests. It needs the authentication and rate limits
  already on the backlog (ADR 0016). The feedback API and files leave room for it (3.5).
- **Automatic tuning from ratings** (D3). After a few hundred ratings, as its own plan.
- **Rating later** from a review screen or from clips (D1).
- **A phone or tablet remote** (D6).
- **Mixing by hand:** seeking, scratching, moving a fader from the screen. The host steers
  choices; the DJ keeps the timing (D9).
- **Visualisers, video, lights.** The display shows the DJ's work, nothing decorative.
- **The style slider** (TR-13 in the transitions plan). The control screen leaves room.
- **Stem separation itself** (TR-06 and TR-07). HU-22 only draws what they produce.
- **A desktop app.** ADR 0018 stands: a web app served by `dj serve`.
