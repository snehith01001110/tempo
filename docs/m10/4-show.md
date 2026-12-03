# M10 tickets 4: the show

Read `plan.md` first. This file is the visual specification of the new console, then the SH
tickets. File references are to commit e866fb9.

The owner's verdict on the M9 console: it works, and it "isn't appealing and satisfying to
look at"; it shows too little and there is too little to do. What was chosen instead: a live
visual show on the DJ Mac, the music as a landscape, with the scientific detail one click
away.

You cannot see. This section therefore says exactly what to draw, with numbers. Follow it,
look at every frame you produce, report faults as facts, and leave the judgement of beauty to
the owner (`docs/ui/visual-checklist.md`).

## 1. What is kept from M9

- **The data.** Waveforms, track detail, artwork, the decision trace, transition detail, the
  heard time, the output meter, steering and ratings (ADR 0027 to 0030). The show is a new
  picture of the same facts.
- **Pure scenes.** Everything drawn is a pure function of data and an output time (AGENTS.md).
  The mock-ups and tests depend on it, and so do frozen frames.
- **One colour, one kind of sound.** Bass `--lane-bass` (#ff6a4d), other instruments
  `--lane-other` (#35d6a4), drums `--lane-drums` (#5aa9ff), vocals `--lane-vocals` (#ffd166);
  LOW, MID and HIGH borrow the first three until a song has stems. No colour is used for
  anything else in the scene: not for keys, not for songs, not for decoration.
- **Numbers** carry units, tabular digits, one precision per quantity, and "—" when unknown.
- **Nothing moves for decoration.** Travel is time. Height is sound. The pulse is the beat.
  Sideways position is the mix. If a motion has no fact behind it, it is not drawn.
- **System fonts.** No font files (the usual font licence is not on the allow list).
- **The display route** (`#/display`) stays, as a clean feed of the same scene: no control,
  no rating, no error other than a lost connection (ADR 0030's rule for that surface).

What changes (ADR 0031, SH-01): one screen instead of two surfaces; the show instead of cards;
the staged reveal becomes short moments inside the scene; a pulse on the beat is allowed
within the limits of section 2.6; the light theme is retired (a scene that is mostly light on
black has no light version).

## 2. The picture

### 2.1 The land

The playing song is terrain on a dark plain, running from the viewer to a horizon. The viewer
travels over it at the speed of the music.

- **Time runs away from you.** The **now line** crosses the screen at 24 % of the window's
  height from the bottom. Music that has played passes under it and fades over the 3 s behind
  it. Music to come approaches from the horizon; 28 s of output time is visible ahead. The
  horizon is at 40 % of the height from the top.
- **Ridgelines.** The terrain is drawn as cross-sections, one every sixteenth note of the
  beat grid (every 8 ms of music where a song has no grid): a line across the road whose
  height at each point is the sound there. Lines on a beat are brighter; lines on a bar's
  first beat brighter again and full width. So the grid is not laid over the picture: the
  picture is made of it, and a tempo change is seen as the lines closing up or spreading.
- **Height is level** in each cross-section: the loudest value of the lane over that
  sixteenth, so a kick between two samples is not lost. Full scale is 18 % of the window's
  height at the now line.
- **Zones across the road,** mirrored about the centre line, each with its lane colour and a
  soft blend into its neighbour:

  | From the centre outwards | With stems | Without stems |
  |---|---|---|
  | Spine (half-width 8 % of the road) | vocals | HIGH |
  | Inner (to 30 %) | drums | MID |
  | Middle (to 60 %) | other instruments | MID |
  | Shoulders (to 100 %) | bass | LOW |

  The road is 46 % of the window's width at the now line. Under each line the terrain is
  filled with the background colour, so nearer ridges hide farther ones.
- **Less detail far away.** Beyond 12 s only beat lines are drawn; beyond 20 s only bar
  lines. Lines fade into the background with distance. This is what stops the far field from
  shimmering.
- **Glow.** Lines are drawn bright and a bloom pass spreads their light. With bloom off (the
  fallback) the picture is the same lines without the halo.
- **The plain** is near black (#05060a at the bottom to #0b1020 at the horizon). A band of
  light along the horizon brightens and dims with the output level averaged over 3 s. It has
  no colour of its own.

### 2.2 Reading where you are

- **The now line** is a thin bright line across the road. Where the terrain crosses it, the
  light is strongest (2.6).
- **Bars are numbered** at the road's left edge every 4 bars, in small monospace digits that
  travel with the terrain.
- **Sections are named** at the road's right edge where they start ("verse", "hook", "drop",
  "breakdown"), travelling with the terrain, readable from 10 s away.
- **The whole song** is a strip along the bottom, 56 px tall, inset 24 px: the same lanes seen
  from above, end to end, the played part dimmed, a playhead, a mark where the DJ will leave,
  and hooks and drops ticked (when AN-02 and AN-04 exist). It keeps the role `progressbar`
  with the name "Position in the track". Hovering it inspects (bar, section, time); it never
  seeks.
- **Top left:** the artwork (64 px, rounded 8 px), the title (44 px, weight 700, one line,
  ellipsis), the artist (20 px, 70 % white), and a row of facts in tabular digits: tempo as
  played ("124.0 BPM"), key, time left.
- **Top right:** "NEXT MIX" (12 px capitals, letter-spacing 0.12 em) over the countdown
  (72 px, weight 600, tabular, `m:ss`), and under it the same in bars ("in 34 bars").

### 2.3 The mix

- **You see it coming.** Where the next transition starts, a **gate** crosses the road: a
  thin arch with the technique in plain words and the bars until it. Past the gate the
  terrain is what will sound: the incoming song's ridges, placed in output time through its
  warp map, exactly where they will be heard.
- **Sideways position is the mix.** Each song's terrain has a sideways offset: 0 when it is
  the only thing sounding, moving out to 1.2 road-widths as its share of the mix falls to
  nothing; the outgoing song moves left, the incoming one arrives from the right. A deck's
  share is its gain against the sum of the gains. During a blend the two terrains slide
  through each other; at the end the new song sits where the old one was. Each cross-section
  takes the offset of its own output time, so well before a mix the two roads are seen
  crossing in the distance.
- **Height is what the mixer lets through.** Each zone's height is the lane's level times the
  fader, that band's EQ and that stem's gain (as M9's mix scene already does). A bass swap is
  the shoulders of one song falling as the other's rise. A filter sweep is the outer zones
  closing in. A muted stem's zone is flat.
- **A mashup is two songs in one terrain.** When one song gives only its vocal, its terrain
  is a golden spine and nothing else; laid over the other song's terrain, whose own spine is
  flat, it reads as one landscape with the vocal of one and the body of the other. The
  caption says whose is whose.
- **Because both songs are drawn in output time, beats that sound together are drawn
  together.** When a blend is beat-matched the ridgelines of the two songs coincide; when it
  is not, they visibly do not.
- **Effects are drawn as what they do to the sound:** an echo as fainter copies of the
  ridges trailing behind at the echo's spacing; a loop as the same ridges arriving again with
  a small repeat mark at the road's edge; a brake as the ridges slowing to a stop at the now
  line; a reverb wash as the ridges losing their edges. Each is computed from the timeline's
  lanes, not animated by hand.
- **Skip pending** (ADR 0026): the gate moves to where the DJ chose, in `--color-warn`, with
  "Skipping" and the countdown.

### 2.4 The DJ's choices, as moments

The M9 display stepped through the decision on a schedule. Here the decision appears inside
the scene, briefly, and the detail is in the inspector (2.7).

| When | What appears | Where |
|---|---|---|
| The next song is chosen, or changes | Up to three candidate tiles (artwork, title, tempo, key) rise at the horizon to the right of the road; two sink; the chosen one stays and becomes the label of the terrain past the gate. If it was not the cheapest single step: "chosen for what follows". Requests and host picks say so and show no candidates | Horizon, right; 6 s |
| 20 s before the gate | One line: the technique and why here ("Bass swap over 16 bars, leaving after this hook") | Caption, top centre; 6 s |
| A link was used (TX-11) | One line with the linking words, five at most ("Both say 'night'") | Caption |
| During the transition | "Mixing · bar 5 of 16" and both titles, the incoming one growing as its share grows | Caption and title block |
| A moment lands (S16) | The now line's light takes the full width of the road for one beat | Now line |
| After the transition | A result chip for 6 s: the technique and its measured numbers in words ("level held · beats 4 ms"), each pass or miss. Clicking it opens the inspector on that transition | Above the song strip, left |

Captions are 22 px, on a dark scrim, one at a time, never over the title or the countdown.

### 2.5 Controls over the show

The show is the whole window. Controls appear when the pointer moves or a key is pressed and
fade 3 s after the last input; they stay while anything is focused, while the set is stopped,
and while a banner is up.

- **Bottom right:** Skip (the one large control, key S). Next to it, small: Not this one (N),
  Technique (T, a short list of the forms this pair allows with their scores), the style
  slider from "regular" to "funky" (when TX-10 exists).
- **Right edge:** Next, the shortlist with Take (1 to 3), and Requests with the search box
  (/). This is the M9 Next card, redrawn as a translucent panel 320 px wide.
- **Bottom left, above the song strip:** the rate card, when a transition has just ended
  (G good, B bad, then reasons), as FB-03 built it. It is the one thing that appears without
  being asked, because a rating not asked for is a rating lost.
- **Top bar, right of the countdown, small:** Inspector (I), Library (L), Set log, a health
  dot (green when every fault counter is zero; a fault turns it red with the number beside
  it), Open display, Fullscreen (F), Stop (kept small and away from Skip), `?` for the keys.
- Panels are dark, 72 % opaque with a background blur, a hairline border, 12 px radius, no
  card inside a card. One accent colour for controls; lane colours are never used on a
  control. Targets are at least 40 px. Every action answers in words within 100 ms.
- Keys never act while a text field has focus.

### 2.6 The pulse, and its limits

- The light where the terrain meets the now line follows the output meter. On each beat it
  kicks: brightness up by at most 35 % of its own range, decaying over 180 ms; on a bar's
  first beat, by at most 50 %.
- **Limits, tested:** the pulsing region is at most 300 × 120 CSS pixels; nothing else on
  the screen changes brightness with the beat; at most 2.5 pulses a second (above 150 BPM
  the pulse is on beats 1 and 3 only). This keeps the scene inside WCAG 2.3.1 with room.
- With Reduce Motion on in macOS: no pulse, no moments animation (captions appear and
  disappear), and the terrain still travels.

### 2.7 The inspector: detail on demand

One key (I) or a click on the gate, a caption or a result chip slides a panel in from the
right, 40 % of the width, over the show, which keeps running beside it. It holds everything
the M9 display showed in its Reveal, Mix and Settle scenes, for the next transition or any
past one:

1. **Why this song:** the shortlist with each candidate's total and its parts as a bar
   (tempo, key, energy, level, moment, technique, link), lower is better and the panel says
   so; Take beside each.
2. **How they line up:** both songs on one grid through their warp maps, the tempo of each
   before and after, the pitch shift, where it leaves and enters in bars and in words.
3. **What the hands do:** the curves this technique moves (faders, bands, stems, filter,
   echo), each with a dot at now.
4. **What was expected and what happened:** the scorecard numbers against their limits, as
   predicted, as auditioned (TX-04) and as measured, in three columns; a repair, if one was
   made, in a line.
5. **The technique's intent** in one sentence, from its doc comment.

Never more than these two levels: the show, and the inspector. Reuse M9's components
(`ui/src/display/Reveal.tsx`, `Mix.tsx`, `Curves.tsx`) restyled, not rewritten.

### 2.8 Still states

Nothing chosen: a dark plain, the product's name, "Choose a music folder". Analysing: the
plain, and one line that counts. Stopped: the last picture, dimmed, with Play. Connection
lost: the last picture frozen and dimmed, with the words (the `alert` role and `data-dimmed`
on `main` stay as the tests know them).

## 3. How it is drawn

- **A scene description first.** A pure function takes the status, the track details and
  waveforms, the transition detail and an output time, and returns everything to draw: for
  each deck its cross-sections (position along the road, heights per zone, brightness,
  sideways offset), the gate, the labels with their world positions, the pulse, the horizon
  level, the captions, the song strip. A second pure function projects world to screen. Tests
  work on these, with no canvas.
- **Two renderers of that one description.** WebGL2, written by hand (no library): lines as
  thin quads with soft edges, fills beneath them, drawn far to near, then a bloom pass at
  half resolution. Canvas 2D: the same lines and fills without bloom. Words are DOM elements
  positioned from the projection, so they stay sharp and accessible.
- **Frozen frames.** `?at=<seconds>&hold=1` on a mock build draws the scene at that output
  time and stops. Every screenshot the tests take is one of these.
- **A governor.** If 30 frames in a row take over 20 ms, or the status reports an underrun in
  the last 10 s, step down: bloom at quarter resolution; pixel ratio 1.5; pixel ratio 1 and no
  bloom; 30 frames a second; Canvas 2D. Step back up after 20 s clean. The audio always wins.
  Drawing stops while the window is hidden.
- **Time** comes from the M9 clock (`ui/src/host/clock.ts`), which follows the heard time.

## 4. Tickets

#### SH-01 · Decisions, ADR 0031, and the development-build fault · S

**Do.**
- **ADR 0031** (amends 0018 and 0030): the decisions in `plan.md` section 1 that concern the
  console; what is kept and what changes (section 1 above); the pulse and its limits; one
  theme. Update the host UI rule in `AGENTS.md` to match: the clean display route keeps its
  rule; the show screen carries the controls.
- **Fix the blank development build.** Under React's `StrictMode` an effect runs, is cleaned
  up and runs again; the channel in `ui/src/host/channel.ts` is closed by the clean-up and
  then posted to ("Channel is closed"). Make its users open the channel inside the effect
  and close that same one, and never post to a closed channel. A unit test mounts the display
  under `StrictMode`.
- Retire the light theme: remove its tokens and run the accessibility check in the one theme.
- Add an M10 section to `docs/ui/visual-checklist.md`.

**Done when.** `VITE_MOCK=1 npm run dev` shows the current screens with no page error (a
Playwright check against the dev server, added to the end-to-end suite); the ADR is written.

#### SH-02 · The scene as data · M

**Do.** Section 3's two pure functions, in `ui/src/show/`, for one song and for two, from the
data M9 already serves. Zone heights come from the three lanes today and from stem lanes when
a waveform has them (the layout codes for stems exist, `ui/src/waveform/data.ts`). Frozen
frames. No drawing yet.

**Done when.** Unit tests, each on recorded fixture data:
- a ridge that sounds at output time t is at the now line at t, within one sixteenth;
- with two beat-matched decks, their bar lines are within half a pixel of each other after
  projection; with an unmatched pair they are not;
- sideways offsets: 0 for a lone deck, ±1.2 road-widths at zero share, crossing during a
  blend, and a function of the lanes only;
- a zone's height is its lane level times fader, band and stem gain; a muted stem is flat;
- level of detail: no sixteenth-note line beyond 12 s, only bar lines beyond 20 s;
- the description is identical for the same inputs (deep equality), and `?at=…&hold=1` selects
  it.

#### SH-03 · Drawing it: WebGL2, glow, a fallback, a governor · L

**Do.**
- The two renderers of section 3 and the governor, behind one interface. No new npm package;
  if you come to believe one is needed, record why the platform was not enough in ADR 0031
  and run `npm run licenses`.
- A **look book**: a Playwright spec that writes frozen frames of the fixture set at
  1440 × 900 and 1728 × 1117 (pixel ratio 2) with each renderer, to
  `ui/test-results/screens/show/`: a quiet intro, a loud hook, a drop, 10 s before a gate,
  three points through a blend, and a moment.
- **Look at every frame** (open the PNG). Fix what can be stated as a fault: a blank or
  mostly empty canvas; lines aliasing or shimmering between two frames 16 ms apart; terrain
  clipped by the window; a zone drawn in the wrong colour; text over text; banding in the
  background. Record what you saw.
- Measurable checks in the spec: at a loud passage, between 8 % and 45 % of the scene's
  pixels are brighter than the background (not empty, not a wall of light); the pulse region
  is inside its size limit; no pixel outside the pulse region differs between a frame on the
  beat and one 90 ms later by more than the terrain's own travel explains.

**Done when.** The look book is produced by both renderers; the checks pass; the frame budget
of `1-groundwork-performance.md` holds in `e2e/perf.spec.ts` on the new scene at
3456 × 2234; forcing the governor through every step in a test keeps the picture drawn; a
WebGL context loss falls back to Canvas 2D without a page error.

#### SH-04 · The show: one song · L

**Do.** The show becomes the console's main route, replacing the M9 control screen's Now
view in one commit (the old components stay in the tree for the inspector). Section 2.1, 2.2,
2.6 and 2.8: terrain, now line, pulse, bar numbers, section names, the song strip, the title
block, the countdown, the still states. `#/display` renders the same scene with no controls.

**Keep what the tests hold on to,** or change the test in the same commit and say why: the
region "Now playing" with a level-3 heading for the title; the progress bar "Position in the
track"; the region "Transition"; the log "Notifications"; "Engine connection: live";
`data-dimmed` on `main`; the buttons Skip, Stop, Resume and "Choose a music folder"; the
region "Rate the transition".

**Done when.** Component tests on recorded fixtures; the end-to-end console flow passes;
frozen frames of every still state and of a song at three points are in the screens folder
and have been looked at; the accessibility check passes; nothing overlaps at 1280 × 720,
1440 × 900 and 1728 × 1117 (a test compares the bounding boxes of every text element).

#### SH-05 · The show: the mix · L

**Do.** Sections 2.3 and 2.4: the gate; the incoming terrain past it; sideways offsets;
heights through the mixer; the candidate tiles, captions and the result chip, driven by a
pure "moments" function of the status, the transition detail and the time (as M9's director
is, `ui/src/display/director.ts`; reuse its tests' shape). Effects drawn from lanes as far as
today's lanes go (echo, filter); loops, brake, reverb and stems follow in SH-10.

**Done when.** Unit tests: the moments sequence for an ordinary transition, a request, a
skip, a plan that changes mid-way, and a transition with less than 8 s of warning. Frozen
frames of each moment and of five points through a bass-swap blend, an echo-out and a cut,
looked at. The end-to-end test sees the gate's countdown and the caption for a skip.

#### SH-06 · Controls over the show · M

**Do.** Section 2.5: the control cluster, the Next panel with Take and Requests, the rate
card, the top bar, appearing and fading, every key, the `?` sheet. Steering answers in words
as M9 built it (ADR 0029).

**Done when.** Component tests for appear, stay and fade; every action reachable by keyboard
alone with a visible focus; keys inert in the search box; the end-to-end flow presses Skip,
takes a shortlisted song, vetoes one, rates a transition; accessibility check passes with the
controls shown and hidden.

#### SH-07 · The inspector · L

**Do.** Section 2.7, from M9's components and data. It opens on the next transition by
default and on any past one from the set log or a result chip. The "auditioned" column and
the repair line appear when TX-04 exists; until then two columns.

**Done when.** Component tests on recorded fixtures for each of the five parts; opening and
closing it never pauses or restarts the scene (a test compares the scene time before and
after); frozen frames with it open at 1440 × 900 show no overlap; keyboard reachable.

#### SH-08 · Library, set log, health and ratings in the same language · M

**Do.** The three views open as sheets over the dimmed show (the scene keeps running behind)
instead of separate pages, in the panels' style. Library: search, sort, Next and Soon, each
song's small strip, stems and analysis state; one quiet line for how many are still being
analysed or separated (PF-03, ST-04). Set log: each transition with its technique in words,
its rating, and a way into the inspector. Health: the fault counters, the budgets of PF-01 as
they stand, what the scheduler is doing (PF-07), the build (personal or sellable) and, in the
personal build, a plain label that says so.

**Done when.** The end-to-end library and log flows pass; component tests; frozen frames
looked at.

#### SH-09 · The set as a journey · M

**Do.** A second, thinner strip above the song strip (24 px): the set so far and the planned
songs ahead as segments whose height is each song's energy (AN-06 when it exists, the
provisional number until then), with a tick at each transition showing its technique family
as a small glyph, its rating if any, and the current position. It is neutral in colour (lane
colours mean sound). Hovering a tick names the transition; clicking opens the inspector on
it. It shows the waves of TX-10 once they exist.

**Done when.** Unit tests of the strip's description from a recorded history (ADR 0027
records); frozen frames at 5 and at 30 songs, with segments still legible at 30.

#### SH-10 · What the show needs from the engine as M10 lands · M

This ticket is done in parts, each when its source ticket lands. Each part regenerates the
schema, the UI types and the fixtures.

| Part | After | What |
|---|---|---|
| Events on the strip and the road | AN-02, AN-04 | Hooks, builds, drops and breakdowns in track detail; ticks on the song strip; section names from the new roles |
| Stems on the road | ST-04 | Stem lanes in the waveform data (HU-22's engine half); the four-zone terrain; "stems ready" per song |
| Vocal lines | AN-03 | A thin line along the spine where a line is sung |
| Techniques in words | TX-02, TX-06 to TX-09 | A plain-words name and a one-sentence intent for every family; the gate, captions and inspector use them |
| Loops, brake, reverb | EN-01, EN-03 | Drawn as section 2.3 says, from the timeline |
| Mashups and teases | TX-07, TX-08 | The golden spine over another terrain; a tease as a short terrain to the right that leaves again |
| Audition | TX-04 | The third column and the repair line in the inspector |
| Style | TX-10 | The slider; the style in each record |
| Links | TX-11 | The link caption |

**Done when.** Each part has a frozen frame from a recorded fixture that shows it, looked at,
and a unit test of its description.

#### SH-11 · Proof: frames, budgets, audio, accessibility · M

**Do.**
- The look book again, on the finished show, at the three sizes, including a mashup, a tease,
  a roll into a drop and the inspector open. Look at every frame; list what you see in
  `docs/acceptance/m10.md` as facts.
- `e2e/perf.spec.ts` on the show through three transitions: draw p95 ≤ 6 ms and frame
  interval p95 ≤ 17.5 ms at 3456 × 2234 on the dev Mac, with the governor never stepping
  down.
- `e2e/audio.spec.ts` with the show open: no underruns, and the longest block no worse than
  1.5 times the run with no browser.
- Accessibility: axe on the show, each sheet and the inspector; keyboard only; Reduce Motion;
  names for the scene ("Now playing", the progress bar, the gate's countdown as a live
  region that speaks at 30 s and 10 s, not every second).
- `docs/ui/visual-checklist.md`, M10: what only eyes can judge. At least: whether the terrain
  reads as the music; whether the glow is pleasant or tiring after ten minutes; whether the
  pulse feels on the beat (the sync offset of M9 still applies); whether a blend's two
  terrains are tellable apart; whether captions are readable at a glance; whether anything
  shimmers; what Chrome does with a window that is covered but not hidden.

**Done when.** All of the above pass or are listed under "Not met" with numbers; the mock-ups
route shows every state of the show on frozen data.
