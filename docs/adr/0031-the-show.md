# ADR 0031: The show: one screen, the music as a landscape

Status: Accepted (2026-12-03). Amends ADR 0018 and ADR 0030. Plan: `docs/m10/plan.md`
section 1; specification and tickets: `docs/m10/4-show.md` (SH-01 to SH-11).

## Context

The owner's verdict on the M9 console (ADR 0030): it works, and it "isn't appealing and
satisfying to look at"; it shows too little and there is too little to do. On 2026-12-03 the
owner decided (`plan.md` section 1):

- The console is a **live visual show**: the music as a landscape. The waveform is a glowing
  ribbon you travel along, pulsing on the beat; the next song's ribbon merges in during a mix;
  position stays readable.
- It is watched **on the DJ Mac, by the owner**. No TV, tablet or phone layout in M10.
- **Show first, detail on demand.** The landscape is the whole screen; the DJ's choices appear
  as short moments inside it; scores, curves and numbers are one click away.

These replace three decisions of ADR 0030: two surfaces with the picture on a TV; "calm, then
scientific" on the display; and "nothing pulses on the beat".

## Decision

**One screen.** The show is the console's main route and carries the controls, which appear
on input and fade (`4-show.md` section 2.5). The room display route (`#/display`) stays, as a
clean feed of the same scene: it shows no control, no rating and no error other than a lost
connection (ADR 0030's rule for that surface holds there).

**What is kept from M9** (`4-show.md` section 1):
- The data: waveforms, track detail, artwork, the decision trace, transition detail, the heard
  time, the output meter, steering and ratings (ADR 0027 to 0030). The show is a new picture of
  the same facts.
- **Pure scenes.** Everything drawn is a pure function of data and an output time. The scene
  is first a description (`ui/src/show/`): one pure function from the status, the track
  details and waveforms, the transition detail and an output time to everything to draw, and a
  second that projects world to screen. Two renderers draw that one description (WebGL2 with a
  bloom pass, and Canvas 2D without), behind one interface, chosen and stepped down by a
  governor. Words are DOM elements positioned from the projection. Frozen frames
  (`?at=<seconds>&hold=1` on a mock build) are that function at one time.
- **One colour, one kind of sound.** The four lane colours of ADR 0030, and nothing else in the
  scene uses colour: not keys, not songs, not decoration.
- Numbers carry units, tabular digits, one precision per quantity, and "—" when unknown.
- System fonts only.
- Time from the heard clock (`ui/src/host/clock.ts`).

**What changes:**
- The show instead of cards; the M9 control screen's Now view is replaced (SH-04) and its
  components stay for the inspector.
- The staged reveal (Candidates, Lock, Align, Plan, Hold) becomes short moments inside the
  scene (`4-show.md` section 2.4), with the detail in an inspector one key away (section 2.7).
  Never more than two levels: the show and the inspector.
- **Nothing moves for decoration.** Travel is time, height is sound, the pulse is the beat,
  sideways position is the mix. A motion with no fact behind it is not drawn.
- **A pulse on the beat is allowed, within limits.** Only the light where the terrain meets the
  now line follows the output meter and kicks on the beat: brightness up by at most 35 % of its
  own range (50 % on a bar's first beat), decaying over 180 ms. The pulsing region is at most
  300 × 120 CSS pixels; nothing else on the screen changes brightness with the beat; at most
  2.5 pulses a second (above 150 BPM, on beats 1 and 3 only). This keeps the scene inside
  WCAG 2.3.1 (three flashes) with room. With Reduce Motion: no pulse, no moment animation,
  and the terrain still travels (travel is the information).
- **One theme.** A scene that is mostly light on near-black has no light version, so the light
  theme is retired (SH-01): its tokens, the kit's switch and its accessibility run are removed.
  The accessibility checks run on the one dark theme.
- **No drawing library.** The renderers are written by hand on the platform (WebGL2, Canvas 2D),
  as ADR 0030 did for the waveform; no npm package is added for them.
- **Audio first.** The governor steps quality down (bloom at quarter resolution, pixel ratio
  1.5, pixel ratio 1 without bloom, 30 frames a second, Canvas 2D) when 30 frames in a row
  take over 20 ms or the status reports an underrun in the last 10 s, and steps back up after
  20 s clean. Drawing stops while the window is hidden. A lost WebGL context falls back to
  Canvas 2D.

## Decisions made while building it (SH-02, SH-03)

Where `4-show.md` gives no number, these were chosen (audio first, then determinism, then
simplicity) and are constants in `ui/src/show/`:

- **Perspective.** A cross-section `z` seconds ahead is drawn at `6 / (6 + z)` of its size at the
  now line. Behind the now line the size grows along that curve's tangent (`1 - z / 6`, 1.5 at
  3 s) and the ground falls linearly to 90 % of the way to the bottom over the 3 s, so played
  music stays inside the window as it fades (true perspective would throw it off screen).
- **Sideways offset** is `±1.2 × (1 − share)²` road widths: the song holding most of the mix
  stays near the centre and two equal songs overlap (slide through each other). A song at
  little share is partly outside the window, as the specification's 1.2 road widths imply.
- **Words** (bar numbers, section names) are shown for the song holding most of the mix only,
  so two sets never cross the road. A silent song's bar lines do not span the road.
- **A song without a beat grid** is cut every 8 ms; for level of detail, every 0.5 s counts as
  a beat and every 2 s as a bar. Past the analysed grid, beats continue at the end tempo.
- **Lines** are 1.8 / 2.4 / 3 CSS px (sixteenth, beat, bar) at the now line, thinner with
  distance, with a soft edge of 3 px at 25 % of their light in both renderers (not the bloom:
  the Canvas 2D fallback keeps it). Brightness 0.5 / 0.75 / 1, fading to 25 % at the horizon;
  levels of detail fade over 2 s instead of popping.
- **Section names** use the roles the analysis has today: intro, full (`high`), quiet (`low`),
  outro, until AN-02 adds more (SH-10).
- **The pulse** light is half the meter's level plus the kick; it is drawn after the bloom so
  it cannot spread outside its box.
- **The horizon band** is 2 % to 10 % white with the 3 s level, 1.2 % of the height wide.
- **Measuring.** Headless Chromium draws WebGL in software (SwiftShader); the frame-budget
  test asks for the Mac's GPU (`--use-angle=metal`), as the browser on the DJ Mac uses it, and
  records which renderer it got. "Brighter than the background" in the look-book check means
  more than 12 of 255 levels above the median of the pixel's row.

## Decisions made while building it (SH-04)

- **The words over the show** (title block, countdown, song strip) are worked out ten times a
  second from a cheap `glance` of the same scene input (no ridges), not from the drawn frame,
  so a frozen frame, a component test without a canvas and the live console show the same
  words (`ui/src/show/hud.ts`, `Stage.tsx`).
- **Which song the title block names:** the one holding most of the mix (the same rule as the
  travelling words), the status's playing song until its detail has arrived. The large title
  is the title tag, else the file name; the artist is its own line. The artwork's generated
  tile is shown neutral in the show (no key hue: no colour stands for a key).
- **The live input:** `playing.position_s` is at the status's `now_s`; the playing song plays
  steadily only between the start of the transition that brought it in and the start of the
  one that takes it out, so an outgoing song is not drawn on past its end. The horizon band
  is the output meter as heard (`heard_s`), power-averaged over 3 s.
- **Travelling words leave at the now line:** bar numbers and section names fade over the last
  0.5 s before it and are not drawn behind it, where they would run under the controls at the
  bottom of the window.
- **An empty plain has no now line:** with no song there is nothing at the now line to mark.
- **The song strip** lays the road's zones across its 56 px height (shoulders at the edges,
  spine in the middle), each lit by its lane's level in the lane's colour; the played part
  keeps 35 % of its light. Without the song's detail yet, it is a plain bar from the status.
  It is the progress bar "Position in the track".
- **Until SH-06** the show sits under the M9 header (views, folder, Stop, Open display, set
  clock, connection), the engine-health strip moves to the other views, and the Next card and
  requests open on a panel one press away ("Next and requests", or the key /). SH-06 replaces
  all three with the controls that appear on input.
- **The room display** draws the same stage with no control; the director still names the
  moment (`data-scene`) for its tests and the perf record.

## Decisions made while building it (SH-05)

- **Moments are a pure function** (`ui/src/show/moments.ts`) of the transitions the status
  names, their details, the heard time and when the next transition's current recipe was first
  seen, as M9's director is. Timings: the candidate tiles for 6 s from the choice (2 s rising,
  2 s with the others sinking, 2 s the chosen one alone); the technique and why 20 s before the
  gate for 6 s, or after the tiles when the choice came later; with less than 8 s of warning no
  tiles and the caption at once until the gate; the result chip for 6 s after a transition.
  One caption at a time: the mix running, else a pending skip, else why. The link caption
  waits for TX-11.
- **Requests and host picks** show one tile that says so ("Requested", "Host pick"), skips
  none (their caption says "Skipping … in m:ss"). "Chosen for what follows" when the chosen
  song was not the cheapest single step (`chosen_rank` above 0).
- **The mixing caption** shows from the moment the status names a transition running (bar 1
  until it is heard): "Mixing · technique · bar k of N", both titles, the incoming one's size
  growing with its share of the faders.
- **A moment landing** (the techniques that declare one: the cut on the one until TX-02): the now
  line goes to full light and up to three times its width, falling back over one beat of the
  incoming song. It happens once per transition, not on the beat, and not with Reduce Motion.
- **Echo** from the lanes: repeats every 0.75 beat (the planner's `echo_delay_beats`; the
  transition detail does not carry the delay), each the line times the send and the feedback so
  far, up to six, until fainter than 8 %. **Filters** from the lanes: each zone times a
  second-order high- or low-pass gain at its lane's centre (low and bass 90 Hz, mid and other
  900 Hz, vocals 1.5 kHz, drums 3 kHz, high 6 kHz), so a sweep closes the zones from the
  outside in.
- **The gate** says "Skipping · technique · in m:ss" for a skip and "technique · in N bars" for
  a planned mix.
- **Pass and miss in words**, not in green and amber: those are lane colours in the show.
- **The result chip** was a plain status until the inspector existed; since SH-07 a click on it
  opens the inspector on that transition.

## Decisions made while building it (SH-06)

- **The header goes on the show.** On the Now route the controls over the show replace the M9
  header: a small top bar (Library, Set log, the health dot, the connection, the music
  folder, Open display, Fullscreen, Stop, `?`) as a row above the words, which move down to
  leave it room. The other views keep the header and the health strip.
- **Appear and fade** (`ui/src/show/controls.ts`): shown on mount and on any pointer move,
  press, wheel or key; faded 3 s after the last one. Faded means transparent only: a faded
  control can still take the keyboard focus, and a focused control (or field) holds them all
  up. They also stay with no set playing, while a sheet or menu is open, and while a banner
  reports a fault now (the connection lost or stalled, the folder failed). The analysis
  notices (analysing, tracks without the beat model) are banners too, but they say nothing
  that needs a hand now, so they do not hold the controls; otherwise a library with one song
  analysed without the model would never let them fade.
- **The Next panel** is the M9 Next card drawn flat on the panel (no card inside a card): one
  short row per song also considered, with Take and its key. Not this one and Technique moved
  beside Skip, so they are not twice on the screen. While the panel shows, the candidate tiles
  do not: the panel lists the same songs with Take, one place at a time. The display (no
  controls) always shows the tiles.
- **Technique** (T) is a short menu of the forms this pair allows with their scores (lower is
  better), the first one focused, Escape closes it.
- **Keys.** S skip, N not this one, T technique, 1 to 3 take, / search, L library, F
  fullscreen, `?` the keys sheet, Esc closes. G, B and 1 to 6 stay the rate card's: while it
  waits for reasons, digits are its, not Take's. No key acts while a field has the focus.
  I opens and closes the inspector (SH-07).
- **No tiles for a choice the page did not see.** The first plan a page sees was made before
  it looked (a page or a display opened mid-set): it gets the usual why caption, no tiles.
  A plan that changes while the page watches gets them.

## Decisions made while building it (SH-08)

- **The views are sheets over the show, named by the route.** `#/library`, `#/log` and
  `#/health` draw the show with one sheet over it; the show stays mounted (the same stage, the
  same frame loop), so the scene keeps running behind. A link, L (library), the health dot,
  Back and Escape open and close them; a click on the dimmed show or Close closes them. Escape
  closes a sheet even from its search box, after a menu or the keys sheet over it.
- **No header and no health strip.** With every view over the show, the M9 header and the
  engine-health strip have no place left: the top bar carries the views (its link marks the
  open sheet as the current page), the health dot counts the faults, the Health sheet says
  what each means. The set clock moves into the Set log sheet's header.
- **One level at a time.** A sheet sits between the top bar and the song strip, the show
  behind a scrim (65 % of the background colour). Under it the Next panel and the steering
  cluster are not drawn, and their keys rest (S, N, T, 1 to 3, /); ?, L, F and Escape still
  answer. The rate card waits under the sheet (hidden, its state and its keys at rest) and
  comes back when the sheet closes while the transition can still be rated.
- **The same language as the show:** groups inside a sheet are flat (no card inside a card),
  artwork tiles are neutral (no key hue), and pass, miss, faults and ratings are said in words
  and weight ("rated good", "gate missed"), not in green, amber or a thumb: those colours are
  lanes in the show.
- **The library's rows** carry the song with its artist under it, a small strip (the loudness
  overview, neutral, from each row's detail), tempo, key, energy, length, what it can be mixed
  with, and whether it has stems. Details are fetched for the rows in view only, once each per
  engine session, without waveforms. One quiet line counts the tracks still being analysed.
  How many are being separated waits for ST-04 (SH-10 "stems on the road").
- **Health's budgets are the ones that can be read live:** the render block's worst against
  PF-01's 25 %, and the show's own draw and frame-interval p95 over its last 10 s against 6 and
  17.5 ms, with the governor's level (the frame loop keeps them in fixed rings,
  `ui/src/show/stats.ts`). Memory and start-up times are measured from outside the engine by
  `dj bench`; the sheet names the command instead of a number it does not have. What runs in
  the background is the analysis line, then the scheduler's heavy jobs in order of right of
  way with each one's state (PF-07's `work`). The
  build (personal or sellable) waits for ST-01, which creates the personal build: until then
  there is one build and nothing to label.

## Decisions made while building it (SH-09)

- **A song is one step of the journey.** Every song gets the same width, whatever its length:
  thirty songs stay legible (41 px each on a 1280 px window) and nothing has to guess how long
  the planned songs will play. The position inside the playing song's step is its share
  played. The songs are the first transition's outgoing song, then each transition's incoming
  song: played (from the set log), running, then planned (from the status), each drawn once.
- **Height is the song's energy** from the library (the provisional number until AN-06), at
  most the strip's 24 px; an unknown energy is a dotted hairline, not a guess. Played steps
  are dimmed, the playing one lit, planned ones faint with a dashed top: neutral grey, since
  lane colours mean sound.
- **Ticks** sit on the boundaries, a 16 px chip with the family's glyph (blend ✕, echo three
  falling bars, filter a falling curve, cut one bar; TX-02's families come with SH-10), a dot
  on the corner for a rating (filled good, a ring bad); words on hover or focus ("a → b ·
  technique · rated good"). A planned tick shows no rating. The ticks are one stop for Tab and
  the arrows move between them; a click opens the inspector (SH-07).
- **The console only.** The journey carries ratings, which the room display never shows.
- **The things above the song strip move up** by the journey's height and a gap (the rate
  card, the result chip, Skip and its cluster, the Next panel, the sheets).

## Decisions made while building it (SH-07)

- **The inspector is a panel, not a sheet.** It covers the right 40 % of the window (at least
  420 px) between the top bar and the journey, undimmed: the show runs on beside it, the Stage
  and its frame loop are not remounted (a test compares the frames drawn and the scene time
  before and after), and nothing behind it is dimmed. It opens on the next transition (the
  pending skip's, else the first planned) with I, a click on the gate or on the caption; on a
  past one from a result chip, a journey tick or a set-log row. Opening it from a sheet closes
  the sheet: never more than two levels. Esc or I closes it; the focus goes back where it was.
- **The Next panel steps aside while it is open** (the inspector lists the same candidates with
  Take beside each), Skip with its cluster moves to the inspector's left and the caption is
  centred over what is left of the show, so steering never waits for the panel to close. The
  live panel is drawn again in half-second steps of the set clock, not ten times a second.
- **The gate has no element of its own.** A click on the canvas is tested against the gate's
  box in the last frame drawn (posts, arch and caption, with 12 px to spare); the pointer
  turns to a hand over it. The keyboard way is I.
- **Two columns until TX-04**: predicted and measured, each against the limit the planner
  holds; the "auditioned" column and the repair line wait for TX-04. "Beats apart" has no
  prediction and no limit in the API today: "—".
- **The technique's intent** is one sentence per template, rewritten in plain words from its
  doc comment in `dj-core` (`INTENT` in `Inspector.tsx`); a template added in the engine fails
  the type check until it has one.
- **M9's pieces reused as they are**: `MoveCurves` (the hands, with now) and `DeckCanvas` on
  `transitionDecks` (one grid through both warps), restyled by the panel around them.
  `LevelCurves` stays on the room display's scenes: the numbers in the table say the same in
  less room.

## Decisions made while building it (owner requests, 2026-12-03)

- **The rating card hides.** The owner: "you should hide the feedback once i give feedback. it
  should also be nice and collapsable so that its hidden." Once a transition is rated the card
  says "Saved: rated good." (or bad) for 1.2 s, then goes and never comes back for that
  transition, also after a reload (a transition the engine reports as rated shows no card). A
  thumbs-up is the whole rating (the up reasons are no longer asked); a thumbs-down waits for
  its reasons until Done or 8 s without a touch, then goes the same way. A refused or lost
  rating stays with Retry. The card is **collapsed by default** to a slim "Rate" pill where it
  stood (bottom left, above the journey), which fades with the controls; the pill or R opens
  it, Hide or R collapses it, and the choice is kept in `localStorage` (`dj.rate.expanded`).
  The keys work collapsed (G, B and R are free on the show): G rates good with only the
  acknowledgement; B opens the card for that transition's reasons without changing the kept
  choice, so the digits that follow are the reasons', not Take's. The region keeps its name
  "Rate the transition"; the pill and Hide are buttons with `aria-expanded`.
- **The Next panel names songs whole.** The owner: the Next panel "is getting cut off" (names
  cut to a few letters beside wide Take buttons). In the show's panel a song is named title over
  artist: the title on up to two lines (then an ellipsis), the artist on one, the whole
  "Artist – Title" in a tooltip. Take is a narrow button (its name stays "Take <song>") and the
  score is small tabular digits. The chosen song's title wraps the same way instead of being
  cut. An artwork tile with no cover and no key is plain: no "—" in it (a dash means an unknown
  number, not a missing picture).
- **One line along the bottom; the journey goes** (amends SH-04's song strip and SH-09). The
  owner, about the journey strip over the song's waveform: "this bottom bar needs improvement.
  its not clear what it is and its also not aesthetic. keep it minimal and simple and clear. it
  should have a clear purpose. so remove it or make it have a clear purpose." Its purpose now:
  where we are in this song, and when the mix into the next one starts. A 4 px line, the part
  played lit, a dot at now; the time played at its left and the time left at its right
  ("1:12", "−1:39", tabular digits); one white mark where the mix starts, labelled "→ <next
  title> · <song time>" ("Skip → …" for a pending skip), gone once the mix has begun. Nothing
  else: no waveform (the landscape shows the music), no sections, no hover. The row of facts
  under the title loses "left", which the line says. The journey (songs played and coming,
  techniques, ratings) is no longer drawn: the Set log sheet lists every played transition
  with its technique and rating and opens each in the inspector, and the next song is in the
  Next panel. The line is in the words over the show, so the room display shows it too: it is
  the same fact for the room, and it carries no control or rating.
- **The detail comes onto the Now screen** (amends "show first, detail on demand" for the
  console's Now screen, 2026-12-03). The owner, with the inspector open: "this panel is super
  cool and has a lot of nice information but i want to make it actually displayed as the
  transition is happening. like it would be cool to see this [what the hands do] somewhere. i
  also would like to see the selection happening for the next song. the next song should also
  be clearly displayed somewhere. make the current song on the top left a little larger so its
  more clear whats playing." On the console's Now screen:
  - **The title block is larger**: a 96 px cover, the title at 56 px, the artist at 22 px.
  - **An "Up next" card stays** at the right, where the Next panel stands (top 268 px, 320 px
    wide): the next song's cover, title (two lines, then an ellipsis), artist, technique and
    the time until the mix. While the controls show, the Next panel (the same song with the
    others and Take) takes its place and the card is not drawn; nor while the inspector is
    open. One place at a time.
  - **The choice, revealed in the card.** When the page sees the planner choose or choose again
    (after Take, Not this one, a replan), the card shows "Considered N songs · chose X" and the
    songs it weighed (the chosen one and the two cheapest others, from the plan's shortlist)
    with their costs and a bar each ("Cost: lower is better"); after 2 s the chosen row is
    marked and the others fade; at 4 s the card is the card again. It is SH-05's tiles (the
    same timing, the same rule that a plan made before the page looked shows none), drawn as
    words and numbers in the card; the console no longer draws the tiles at the horizon. The
    inspector still opens the full choice.
  - **The mix panel**: from 8 s before a transition starts to 4 s after it ends, a panel at the
    left under the title block (opposite the card, clear of the road's middle and of the Skip
    cluster, and in view beside the inspector) says "In 5 s", "Mixing" or "Mixed", A → B, the
    technique, and draws M9's `MoveCurves` (the inspector's "what the hands do") with now at
    the output time, moved in tenths of a second. It fades over 0.6 s at each end of its
    window. Like the scene, it is a pure function of the transition's detail and the output
    time (`mixAt` in `ui/src/show/upnext.ts`), so the look book freezes it
    (`?hud=1&console=1`).
  - The room display is unchanged by this: it keeps the tiles at the horizon and has no card
    and no mix panel (it is a clean feed for the room; the mixer's curves are detail for the
    owner).
  - **The caption's button lies over its words** instead of holding them (SH-07 named it "Open
    the inspector" with the words as its description). The accessibility check, now run while
    a caption shows, failed WCAG 2.5.3 (label in name: the visible words were not part of the
    name). The button now covers the caption with no text of its own, so the name stays "Open
    the inspector", the words stay the description, and "Skipping · …" still never answers to
    "Skip". Its focus ring is drawn inside the caption.

## Decisions made while building it (SH-10, the parts whose engine side has landed)

- **Events are words on the road, not ticks on the line.** SH-10's table asks for ticks on the
  song strip; the owner's amendment above made the strip one line with "nothing else". So
  builds, drops, breakdowns and hooks are named where they start, at the road's right edge, as
  the section names were: a section's name is its analysis label (AN-02: intro, verse, hook,
  bridge, breakdown, build, drop, outro), and the coarse role ("full", "quiet") only when the
  analysis gave none. The line keeps its one purpose.
- **The four zones need the stem waveform's points to match the mix's.** A song whose stems
  are ready is drawn with vocals on the spine, then drums, other and bass to the shoulders,
  from `/v1/tracks/{id}/stems/waveform` merged into its waveform (`withStems`); with any other
  point count it keeps its three bands. The console asks for a song's detail again when the
  status counts more songs separated (stems arrive mid-set, ST-04); the title block's facts say
  "stems" once they are drawn.
- **A sung line is a thread, in the vocals' colour.** Where the song's vocal lines say a line
  is sung, a 2 px line runs along the spine from one sung ridge to the next (not across a gap
  of more than 2.5 s), as bright as the ridge and the vocal stem's gain. It is drawn per ridge
  before the ridge's fill, so nearer ridges hide it as they hide each other; the WebGL buffer
  keeps a fixed size per ridge (a thread quad, empty when not sung). Vocal lines are taken
  when a set starts (from the vocal stem when ready, else Apple's activity analysis in the
  sellable build, ST-06) and stay for the set; the library says which source it was.
- **A loop draws its ridges again.** A warp's jump (EN-01: two points at one output time) splits
  a song into stretches; each stretch maps song time to output time by itself, so a looped
  bar's ridges arrive once a pass. At each seam the road names the pass at its right edge
  ("↻ 2 of 4", small and tabular like bar numbers), in place of a section name there. The mix
  panel says which song repeats and which pass plays ("A repeats 4 beats · 2 of 4").
- **Recordings pin Apple's activity analysis off.** On macOS 27 it hears voices that are not in
  a synthetic song; the recorders and the stems test set `system_activity = false`, so the
  fixtures are the same on every Mac. The songs with stems are recorded apart
  (`songs.json`), two runs in one state directory, so the first four songs' recording, and
  the tests on it, did not move.

## Decisions made while building it (SH-10, second half: audition, added clips, effects)

- **Three columns from now on.** TX-04 exists, so the inspector always shows Predicted,
  Auditioned, Measured and Limit; "—" where a number is unknown (the audition keeps no beat
  offset). The line under the table says how it was settled: passed as planned, repaired (what
  the first pick failed and the repairs in words, oldest first), another candidate, none passed
  (the best plays), or played from the prediction and why. A played transition whose measured
  numbers equal its audition's says it was measured by its audition's render (TX-04 does not
  measure it again live). The transition detail carries the note as the record keeps it.
- **A clip a transition adds is a road of its own** (EN-02's tease, acapella, loop), with the
  clip's role and stems in the detail's `decks` after the outgoing and incoming ones. It plays
  only the stems it names; without stems, the mix if it names the drums, nothing otherwise, as
  the engine does. Its share of the mix moves it sideways as any song: a tease of the incoming
  song comes in from the right under the song that plays and leaves again. What it is ("tease",
  "voice", "loop") is named at its start on the right edge, in place of a section's name there.
- **A song's vocal alone takes no share.** A clip of only the vocals lies over the song it
  sings over (the loudest other song there, its sideways place), never leads the words, the
  song strip or the pulse, and is drawn as its spine alone: the mashup of section 2.3. The
  caption says "Voice of A · music of B" while it sings, then mixing as before.
- **A brake is drawn from the varispeed lane, to the stop.** From the lane's first point the
  song is read at the lane's rate (song seconds per output second, the engine's sample rates
  taken as equal) until the clip ends or the rate reaches 0; the level follows the rate below a
  quarter speed (`engine.varispeed.fade_below_rate`'s default). The ridges spread out as the
  song slows and end at the stop. A spin-back's backward part is not drawn (the road does not
  run backwards); its level is 0 there anyway.
- **A reverb wash softens the ridge.** Each ridge carries its deck's reverb send; the renderers
  widen its soft edge by up to 8 px and fade its core by up to 60 % with it (WebGL: a ninth
  float per vertex, the soft edge's width). No tail is drawn after the fader closes.
- **A story's steady play ends where its transition starts,** as the live console bounds it
  (`live.ts`): before, the look book's outgoing song ran on past a cut ahead of the now line.
- Nothing the planner compiles yet writes a tease, an acapella, a brake or a reverb send
  (TX-07 to TX-09), so the frames are built in the look book from the recorded songs, as the
  loop was; the audition frame is the recorded one, its repair made in the look book (the
  fixture songs passed at the first render).

## Decisions made while building it (SH-10, third part: techniques in words, the style)

- **One place names a technique** (`ui/src/display/techniques.ts`): each family's plain name
  (`TEMPLATE_LABELS`) and one-sentence intent (`INTENT`, moved there from the inspector), both
  `Record`s over the generated union, so a family added in the engine fails the type check
  until it has words. The gate, the why, skip and mixing captions, the result chip, the Up
  next card, the mix panel and the inspector name a transition through it.
- **The name changes only where the parameters make another move to the ear**: a vocal-only
  echo-out is "Vocal echo out", a reset is "Brake to a stop" or "Spin-back". Every other
  form keeps its family's name; the Technique menu and the set log (which have no parameters)
  name the family.
- **What was chosen is a phrase, not a name** (`techniqueHow`): the swap point of a blend,
  the echo's delay and tail ("a ¾-beat echo ringing 2 bars"), what a filter sweeps, a cut's
  silence, whose voice over whose music (acapella bridge, mashup passage, with its bars), the
  tease's bars and how far ahead, a loop-in's passes, a moment's beats and its riser, a
  double drop's bars (beats when the outgoing song's bars are not of four). Families whose
  name and intent say everything (quick blend, crossfade, part swap, drums bridge) add none.
  The roles are named for where the words stand: "this song" and "the next song" in the why
  caption (before it plays), A and B in the mix panel (which labels them so), "the old song"
  and "the new song" in the inspector (as the intents say).
- **The why caption stays one line.** "Name over N bars: phrase, leaving at …" for the
  families whose length is the overlap; the tease, the mashup, the loop-in and the moments
  say their length in the phrase. At more than 84 characters (one 900 px line at 22 px) where
  the song is left gives way to what the technique does; the caption still never wraps.
- **The style slider** sits in the cluster at the bottom right, before Not this one: "Style",
  a 112 px track with "regular" and "funky" under its ends inside the 40 px target, the value
  in tabular digits ("—" with no set). It shows the status's `style`; a drag sends
  `{kind: "style"}` once when let go, keys and the wheel 600 ms after they settle (each send
  replans), and the slider holds the chosen value until the status says it (a refused or lost
  send goes back). The answer is the usual toast ("style 0.70 from the next transition
  planned"). It fades with the controls and holds them while focused; the room display has
  none. A slider is not a field: the show's letter keys still act while it has the focus
  (arrows, Home, End and the page keys are its own). Beside the inspector the word "Style" is
  for screen readers only, so the cluster keeps one row in a 1280 px window.
- **The style in each record**: the transition detail and the set log carry `style`. A
  transition that waits shows the set's style; once it has started, the style its record
  keeps (`dj play` takes it from the set log entry it writes then). The inspector's lead says
  it ("Echo out · next · style 0.70"). A committed transition that a style change did not
  replan shows the new style until it starts, as its record would (ADR 0036 keeps no style
  per planned step).
- **The look book's clip and effect stories carry their families now** that TX-07 to TX-09
  plan them: the tease is a tease and recall (4 bars, 16 ahead, no voice), the mashup a mashup
  passage (the incoming song's voice, 8 bars), the brake a reset (2 beats) and the wash a
  reverb wash (8 beats). A story of no bars is a landing on the one, as the cut was.
- **Not done here:** the link caption (TX-11 had not landed; done below, "SH-10, link
  caption").

### SH-11: the proof

- **The countdown speaks twice.** The "Next mix" timer stays a silent `timer`; beside it a
  polite live region holds words that change only when the shown count reaches 0:30 and
  0:10 ("Next mix in 30 seconds, into …", "Skipping in 10 seconds, into …"), and empties
  once the mix begins. So a screen reader hears each mix announced twice, never a second
  ticking (`spokenCountdown`, pure).
- **A roll is said as one.** A run of jumps back to one place whose passes shorten (TX-09's
  roll into a drop: 2 beats, 1, ½, ½) reads "A rolls 2 beats down to half a beat · 2 of 4",
  and its last pass, not its first, bounds when the line shows.
- **No word over another on the road.** Projection keeps the nearest word and leaves out a
  farther one whose box would touch it (a roll's repeat marks come a fraction of a second
  apart and piled up 6 s ahead with the section's name). Pure; a word left out comes back
  as it nears and the gaps widen.
- **Beside the inspector the bottom-left box rises over the controls.** The cluster then
  reaches the window's left; the rate card and the toasts above it stand 172 px up (96 px
  plus Skip's 64 px plus a gap), so no toast or card lies over a control. They may lie over
  the lower part of the mix panel, as the corner's toasts did.
- **The inspector's body takes the keyboard focus** (it scrolls; axe's
  `scrollable-region-focusable`), with the focus outline of the panel.
- **The look book's roll story is the recorded one** (`story=roll`): the transition an
  audition settled, as the engine planned it, the outgoing song played from its deck's first
  warp point. The mock-ups index (`#/mock`) lists every state of the show as a query of
  `#/mock/show`: the moments, five points through each mix, the engine's parts, clips and
  effects, the roll, techniques in words, a pending skip, Reduce Motion, an unmatched blend,
  long titles, the still states, the sheets and the inspector four ways. The M9 scenes stay
  listed below them.
- **The audio check's bound is 1.5 times the quiet run** (was twice), or the quiet run plus
  250 µs when its worst block is that small; the ratio itself is reported.

### SH-10, link caption (TX-11, ADR 0036)

- **The link caption follows the why caption.** When the next transition's record carries a
  link, the caption says it for `CAPTION_S` (6 s) right after the why caption, and never past
  the gate: with the usual warning, the why from 20 s to 14 s before the gate, the link from
  14 s to 8 s. One caption at a time stays: the mix running, else a pending skip, else the
  why, then the link. The technique's timing proved in SH-11 is unchanged. A choice made too
  late for both (the why runs to the gate), and a skip, show no link: the link says why a
  song was chosen, which a skip's caption does not explain either. The tiles keep their
  place (the console has none; it has the Up next card).
- **Its words** (`linkText`, pure), from the record's kind and words (at most five):
  "Both say ‘night’" (more words: "‘a’, ‘b’ and ‘c’", as many as fit), "Two from
  Northern Lamps", "A run from the 1980s", "Key lift +2 semitones (1m → 3m)" (a number has
  its unit; the keys in Open Key, or number-and-letter codes when the console is set to
  them), "A change: slower and fewer drums". At most 84 characters on one line, as the why
  caption: fewer title words first, else cut with an ellipsis. Missing words give the kind
  alone ("Two in a row from one artist", "Key lift"); a title-word link with no word, none.
- **Where the link comes from:** the status's transition (`TransitionView.link`) at once,
  else its detail's `spec.link`. The region is named "What links the songs"; on the console
  it opens the inspector as the other captions do; on the room display it is words only,
  no button (a caption is neither a control, a rating nor an error).
- **Proved on hand-made links**: the recorded fixture library has no tags, so the recorded
  status has `link: null`. `LINK_MOCKS` in the look book holds one invented link of each
  kind and a title-word link of five words; `#/mock/show?…&link=<name>` puts one on the
  blend story's transition.

## Consequences

- `AGENTS.md`'s host UI rule names this ADR: the display route keeps ADR 0030's rule; the show
  carries the controls.
- The M9 mock-ups (`#/mock/<scene>`) stay listed below the show's own states (SH-11).
  Display tests that hold on to roles and names are kept or changed with a reason in
  the same commit (SH-04).
- What only eyes can judge is on `docs/ui/visual-checklist.md` under M10.
- The pulse limits are tested in the browser (SH-03): the region's size, and that no pixel
  outside it changes between a frame on the beat and one 90 ms later by more than the
  terrain's travel explains.
