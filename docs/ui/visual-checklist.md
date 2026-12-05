# Visual checklist

What a person must check by eye, because an agent cannot see the UI (the listening checklist
does the same for ears). The end-to-end tests write screenshots of each state to
`ui/test-results/screens/`; CI keeps them as the `ui-e2e` artifact. Look at those first, then
check the items below on the real setup: the DJ Mac with its sound card, in the booth.
`scripts/console <music folder> --real` runs it the way it will run at an event.

Record each check with the date, the build (commit) and who checked.

## In the booth

- [ ] The track name and the set clock are readable at arm's length in the dark, in the dark
      theme.
- [ ] The Skip button and the navigation are easy to hit on the booth tablet (48 px targets).
- [ ] Nothing on the Now Playing screen moves when nothing is happening: the position bar and
      the clock move, the rest stays still.
- [ ] With "reduce motion" on in macOS, the spinner and the progress bar stop animating.
- The light theme was retired in M10 (ADR 0031): there is nothing to check in light mode.

## States

- [ ] Kill `dj serve` while the page is open: the red banner appears within about a second,
      the badge says "offline" or "reconnecting", the screen dims and keeps the last track.
- [ ] Restart it with `--resume`: the page reconnects on its own and shows the resumed track.
- [ ] Unplug the audio interface while playing: the yellow "clock has stopped" banner appears
      (stalled, not offline), and clears when the device comes back.
- [ ] A refused command (play the current track next, from curl) shows its reason in a toast.

## Skip (M8, ADR 0026)

- [ ] After one Skip, the Transition panel shows an amber "Skipping" badge, the song it will go
      into, the technique and a countdown with its clock time, and "Press Skip again for
      sooner."; after a second Skip the badge reads "Skipping sooner" and the hint is gone
      (`ui/test-results/screens/2-skip-acknowledged.png`).
- [ ] The Skip button's tooltip reads as an ask ("at the next good moment, within a minute").

## Rating a transition (M9, FB-03)

- [ ] During a transition, and until three minutes after it, the Transition panel shows "How
      was that?" with Good and Bad; after a tap the chosen one is outlined and six reason
      chips appear, numbered 1 to 6, with "More…" (`ui/test-results/screens/3b-rated.png`).
- [ ] A chosen chip is filled with the accent colour; the text on it is readable.
- [ ] The card never covers the Skip button or the next track, and the toasts do not hide
      the chips on a 1280 × 720 window.
- [ ] Keys G, B and 1 to 6 work without clicking into the page first, and do nothing while
      typing in a text field.
- [ ] "Saved: it goes into the feedback report." appears within a moment of each tap; with the
      engine stopped, "Not saved: …" and a Retry button appear instead.

## The host UI mock-ups (M9, HU-08)

Screenshots: `ui/test-results/screens/mockups/<scene>-<width>x<height>.png` (`npm run
build:kit`, then `npx playwright test e2e/mockups.spec.ts` in `ui/`), or open
`#/mock` in a kit build.

- [ ] Lane colours: bass red, other green, drums blue read as three different things at a
      glance on the TV, and the dimmed (played) part reads as the same colour, darker.
- [ ] From across the room: the big number, the song title and the BPM and key can be read;
      the lane labels and bar numbers can at least be found.
- [ ] Solo feels calm: one waveform, nothing competing with it.
- [ ] Reveal, Candidates: the tiles and their score bars are understandable without
      explanation; "lower is better" is enough.
- [ ] Reveal, Align: it is visible that the two songs' bar lines meet.
- [ ] Mix: the leaving song above, the arriving one below; the mixer chart and the level chart
      are legible; "SKIP", "REQUEST" or "HOST PICK" shows only when it applies.
- [ ] The control screen at 1280 × 720: nothing scrolls; Not this one, Technique and Skip are
      within reach; the shortlist reads as "what else the DJ considered".

## The control screen (M9, HU-17)

- [ ] At 1280 × 720 and up: the strip (song, overview, position, BPM, key, health dot, Skip),
      Next (pick, why, Not this one, Technique, the shortlist with Take), Transition (with the
      rate card) and Requests all fit; nothing important scrolls out of view
      (`ui/test-results/screens/3b-rated.png`).
- [ ] Toasts appear bottom left, over the health strip, and never cover the rate card, the
      shortlist or Skip.
- [ ] The why line reads as a reason ("same key · 2 BPM apart · energy up").

## Library (M9, HU-19)

- [ ] Columns line up with their headings; sorting shows ▲ or ▼ on the sorted column
      (`ui/test-results/screens/7-library.png`).
- [ ] Opening a song shows its shape with section names, its facts, and in plain words why it
      is limited when it is (`8-library-song.png`).
- [ ] With a few thousand songs, scrolling stays smooth.

## The room display on the TV (M9, HU-09 to HU-16, HU-21)

- [ ] Open display from the header, drag it to the TV, press F: it fills the screen; the
      pointer hides after 3 s; Identify shows "DISPLAY" on the TV.
- [ ] The waveform scrolls smoothly at 60 fps on the TV (the measured budget is headless; this
      is the real one), and stays in time with the sound. If the picture runs ahead or behind,
      the sync offset needs setting.
- [ ] Before each mix the reveal plays: the candidates with their scores, the pick, the two
      songs lining up on one grid, the plan, a countdown in bars.
- [ ] With the display window covered by another window (not minimised), the console and the
      audio stay smooth (`curl -s localhost:7878/v1/metrics | grep xruns` stays 0).
- [ ] With macOS Reduce Motion on, scenes change without sliding and the reveal shows final
      frames.

## Audio first

The end-to-end audio check runs on a silent virtual device; it is a smoke test. On the real
sound card:

- [ ] Play a set for 30 minutes with the console open in a browser on the same Mac, switching
      views and leaving it in the background. `curl -s localhost:7878/v1/metrics | grep xruns`
      stays at 0, and `dj_render_max_microseconds` stays well under
      `dj_block_budget_microseconds`.
- [ ] Repeat with the console open on a tablet on the LAN instead (needs `--listen` on the
      LAN address and `--allow-host`; see ADR 0019 for what that exposes).

## M10: the starter website (RL-10)

`site/index.html`, screenshots `ui/test-results/screens/site-dark.png` and `site-light.png`
(written by `npx playwright test e2e/site.spec.ts` in `ui/`). Axe finds no WCAG A or AA
violation in either scheme; the rest needs eyes:

- [ ] The page reads as a product page in both colour schemes, at a laptop width and at a
      phone width (resize the window to about 400 px).
- [ ] Every placeholder in square brackets is replaced before it is published, and the
      privacy, licence and notices pages exist.

## The show (M10, ADR 0031)

Frozen frames: `ui/test-results/screens/show/` (the look book, SH-03). Check on the DJ Mac's
own screen, in a dark room and in daylight. SH-04 to SH-11 add their items here.

- [ ] The development build (`cd ui && VITE_MOCK=1 npm run dev`) shows the console and the
      display, not a blank page (SH-01).
- [ ] With macOS in light mode the console stays dark and readable; nothing renders as dark
      text on a dark surface.
- [ ] The terrain reads as the music: louder passages are taller, a drop is visible coming, the
      bass shoulders and the vocal spine can be told apart.
- [ ] The glow is pleasant, not tiring, after ten minutes; with bloom off (the Canvas 2D
      fallback) the picture is still clear.
- [ ] Nothing shimmers or crawls: the far field (beat and bar lines only) stays calm while the
      terrain travels.
- [ ] Two terrains in a blend are tellable apart, and their bar lines visibly coincide when the
      blend is beat-matched.
- [ ] The pulse at the now line feels on the beat (the sync offset of M9 still applies), stays
      inside its region, and is not felt as flashing.
- [ ] Bands of colour do not show in the dark gradient of the plain (8-bit banding).
- [ ] A window covered by another (not minimised): what Chrome does with the drawing, and that
      the audio stays clean (`xruns` stays 0).
- [ ] The look book (SH-03, `ui/test-results/screens/show/<moment>-<renderer>-<size>.png`):
      WebGL and Canvas 2D frames read as the same picture; the Canvas 2D one is acceptable as a
      fallback.
- [ ] A song at 170 BPM (`moment-*.png`): its sixteenth lines are about 5 px apart at the now
      line and nearly merge into bands; whether that reads as texture or as noise.
- [ ] During a blend, the song with little share is partly outside the window (by design:
      1.2 road widths); whether that reads as arriving and leaving, or as clipped.
- [ ] Bar numbers near the gate sit on the gate's posts (`before-gate-*.png`); whether that
      hinders reading either.
- [ ] The empty upper 40 % of the window (sky) before SH-04 puts the title and countdown there.

### The show as the console (SH-04)

Frames: `ui/test-results/screens/show/hud-*.png`, `still-*.png` and `console-*.png` (written by
`npx playwright test e2e/showscreen.spec.ts` in `ui/` after `npm run build && npm run
build:kit`).

- [ ] From the sofa: the title (44 px), the countdown (72 px) and "in N bars" can be read at a
      glance; the facts row (BPM, key, time left) can be read up close.
- [ ] A long title ends in an ellipsis before the countdown (`hud-*-tagged-*.png`).
- [ ] The song strip reads as the song seen from above: red edges for bass, green for the
      middle, the thin blue line of the highs in the centre; the played part reads as dimmed,
      the leaving mark as where the DJ will leave.
- [ ] Hovering the strip says bar, section and time, and clicking it does nothing.
- [ ] The still states (`still-*.png`): the plain with the name and the button reads as a
      start screen; Stopped shows the last picture dimmed behind the words; a lost connection
      freezes and dims the picture.
- [ ] On the live console (`console-*.png`) the M9 header and a banner take the top of the
      window until SH-06; whether the show still reads as the main thing.
- [ ] Skip and "Next and requests" sit over the near part of the road, bottom right; whether
      they hide anything that matters.

### The DJ's choices as moments (SH-05)

Frames: `ui/test-results/screens/show/moment-*.png` and `mix-*.png` (`e2e/showscreen.spec.ts`).

- [ ] The candidate tiles rise at the horizon right of the road and read as "the songs it could
      play next", not as buttons; the two that sink leave without a jump.
- [ ] The "why" caption reads in one glance at the top centre and is gone before the gate.
- [ ] "Mixing · technique · bar k of N" with the incoming title growing: the growth is felt over
      the blend, not seen as a jitter.
- [ ] An echo-out: the fainter repeats behind each line read as echo, not as a second song or
      as a rendering fault; they stop where the send closes.
- [ ] A filter sweep closes the zones from the outside in, and that reads as "filtered".
- [ ] A cut: the now line's flash across the road for one beat is noticed and is not harsh;
      nothing flashes on a blend.
- [ ] The result chip (pass and miss in words) is readable from the operator's chair and not
      from the room.
- [ ] The gate's "Skipping · technique · in 0:10" is clear against the warning colour.
- [ ] An echo-out once the incoming song holds the mix: the outgoing song and its repeats are
      pushed to the left edge, small (`mix-echo-50`). Is the echo still read as the old song
      leaving, or is it lost?
- [ ] On the live console the notifications (toasts) sit over the left of the song strip
      (`live-skip`).

### The controls over the show (SH-06)

Frames: `ui/test-results/screens/show/controls-{shown,faded,rated}-1440x900.png`
(`e2e/controls.spec.ts`).

- [ ] The controls fading 3 s after the last input is calm, not a flicker; they come back at
      once on a move or a key.
- [ ] Skip reads as the one large control; Stop, small at the top, is not pressed by mistake.
- [ ] The Next panel's rows (song, cost, Take with its number) read in a glance at 320 px.
- [ ] The focus ring is visible on every control over the bright terrain.
- [ ] The `?` sheet is readable and closes the way it is expected to.
- [ ] The health dot's green and red read as health, not as a lane colour.

### Library, set log and health as sheets (SH-08)

Frames: `ui/test-results/screens/show/sheet-{library,log,health}-<size>.png` (frozen, from the
kit) and `sheet-*-live-1440x900.png` (the live console) (`e2e/sheets.spec.ts`).

- [ ] A sheet reads as over the show, not as a new page: the show dimmed and still moving
      behind it, the top bar above it.
- [ ] The show's title and countdown show at the sheet's sides, dimmed; whether that is calm
      or distracting.
- [ ] Each library row's small strip reads as the song's loudness from start to end (the
      fixture songs are nearly flat, so a real library is needed for this).
- [ ] "rated good", "gate missed" and the Health sheet's faults read as clearly as the green
      and amber badges did, without colour.
- [ ] The open view's link in the top bar reads as the current one.

### The set as a journey (SH-09)

Frames: `ui/test-results/screens/show/journey-{5,30}-<size>[-hover].png` and
`journey-live-1440x900.png` (`e2e/journey.spec.ts`).

- [ ] The strip above the song strip reads as the set: what was played, where it is now, what
      is planned; it does not read as a second song strip.
- [ ] The energy heights (8 to 21 px in the 30-song frame) can be told apart on the played,
      dimmed steps; if not, the played steps are too dim.
- [ ] At 30 songs the glyphs (✕ blend, bars echo, curve filter, bar cut) and the rating dots
      can be told apart without hovering.
- [ ] The hover words above a tick never cover anything that matters.
- [ ] The playing step, lit near white, does not pull the eye from the show
      (`journey-live-1440x900.png`, where the live songs have no energy yet and every step is
      a hairline but that one).

### The inspector (SH-07)

Frames: `ui/test-results/screens/show/inspector-{next,played}-{1440x900,1280x720}[-end].png`,
`inspector-live-1440x900.png` and `inspector-live-played-1440x900.png` (`e2e/inspector.spec.ts`).

- [ ] The panel reads as detail beside the show, not as a page over it; the show beside it
      still reads as the show.
- [ ] Each candidate's parts bar and its words under the name read as one row with its score
      and Take.
- [ ] Both songs on one grid: the leaving song above, the entering one below, and the playhead
      at the pivot (or at now during the transition) are clear at 150 px tall.
- [ ] The mixer's curves (M9's, at 12 px labels) are legible in the panel's width; the dot at
      now reads.
- [ ] Predicted, measured and limit read as a table; "Every gate met" or the miss in bold is
      seen without hunting.
- [ ] The caption, moved to the middle of what the panel leaves, does not look misplaced.

### Owner request: the rating card hides

Frames: `ui/test-results/screens/show/rate-{collapsed,open,gone}-1440x900.png` and
`controls-rated-1440x900.png` (`e2e/controls.spec.ts`).

- [ ] The collapsed "Rate R" pill is findable when the controls show and does not draw the eye
      from the show; faded, it is gone.
- [ ] Opened, the card's Hide button reads as the way to put it away again.
- [ ] The "Saved: rated good." pill is quiet, and its going after 1.2 s does not feel abrupt.

Next panel frames: `ui/test-results/screens/show/next-console-{1280x720,1440x900,1728x1117}.png`
(`e2e/showscreen.spec.ts`).

- [ ] Each "Also considered" row reads as one song: title, artist under it, the small score
      and Take, with the key at its left.
- [ ] A tile with no cover and no key reads as "no picture", not as a missing value.

The line along the bottom: `hud-*-{1280x720,1440x900,1728x1117}.png` and `console-*.png` in
`ui/test-results/screens/show/` (`e2e/showscreen.spec.ts`).

- [ ] The line says "where we are, and when the next mix starts" without a legend.
- [ ] The marker's words read as belonging to the mark, at either end of the line.
- [ ] Nothing along the bottom draws the eye from the show.

The Now screen with the detail on it: `ui/test-results/screens/show/now-{upnext,choice-rise,
choice-chose,mix-coming,mix-50,mix-echo}-{1280x720,1440x900,1728x1117}.png` and
`now-live-{card,mix}-1440x900.png` (`e2e/nowscreen.spec.ts`).

- [ ] The larger title block reads at a glance from the DJ's distance and does not crowd the
      caption under it.
- [ ] The Up next card reads as "the next song" at a glance; it does not compete with the
      countdown above it.
- [ ] The choice reads as a decision made, not as a loading animation: "Considered N songs ·
      chose X", the costs, then the chosen row marked.
- [ ] The cost bars (lower is better) are not read the wrong way round.
- [ ] The mix panel's curves and its moving now line are legible at 380 px wide; the panel
      does not hide the part of the road that matters during a mix.
- [ ] The panel's fade in and out at the edges of its window does not feel abrupt.

## M10: the Licences sheet (RL-03)

Screenshot `ui/test-results/screens/licences.png` (from `npx playwright test e2e/licences.spec.ts`).

- [ ] Health → Show licences: the notices are readable, scroll inside their box, and the box
      does not push the rest of the page off screen.

## M10: key notation (RL-04)

Screenshot `ui/test-results/screens/sheet-library-live-1440x900.png` (from `npx playwright test e2e/sheets.spec.ts`).

- [ ] Library: the "Keys" setting sits beside the search without crowding it; each choice
      (names and Open Key, names, Open Key) fits the Key column (`F♯m · 12m` is the longest)
      without clipping or wrapping.
- [ ] The artwork tiles keep their colours from before; the code on a tile is readable.

## M10: the API token (RL-05)

Screenshot `ui/test-results/screens/5b-key-refused.png` (from `npx playwright test e2e/console.spec.ts`).

- [ ] After an engine restart with a new token, the red banner ("did not accept this page's
      key") reads clearly above the other banners and says what to do.
- [ ] `scripts/console` opens the console with the token, and the address bar shows no token
      a moment later.

## M10: waiting for the first songs (PF-03)

Frame: the `analysing` mock-up in `#/mock` (pending 107, the set starts after 6 more, in about
75 s), and the console header while a new folder is analysed under a playing set.

- [ ] The waiting screen reads as progress, not as stuck: what is being done (tempo, beats,
      key and sections), how many more songs before the set starts, and about how long.
- [ ] "107 songs to analyse in all; the rest join the set while it plays." reads as a quiet
      second line, not a warning.
- [ ] Health's line that tracks are still being analysed and join the set when done is quiet.

## M10: the app (RL-06)

Build it with `scripts/app`, then open `target/app/dj.app` (or run
`DJ_HOME=$PWD/target/app-home target/app/dj.app/Contents/MacOS/dj`). WebKit's screenshots are
in `ui/test-results/screens/webkit/` and `ui/test-results/screens/show/webkit/`.

- [ ] The show moves smoothly in the app's window: run
      `swiftc -O app/probes/webgl2.swift -o target/app-probe-webgl2 && target/app-probe-webgl2`
      with the screen on and the window in front; it prints the frame rate it reached
      (`fps`, `gap_ms_p99`). It could not be measured with the screen locked.
- [ ] The window opens with "Starting…", then the console; the title is the product's name.
- [ ] "Choose music" opens the native folder panel over the app, starting in Music, with the
      button "Play"; choosing a folder plays it, Cancel changes nothing.
- [ ] File > Choose Music Folder… (⌘O) does the same; Open Display (⇧⌘D) and the console's
      "Open display" open one display window, on the other screen when there is one.
- [ ] Help > Licences shows the notices; About shows the version, build and commit.
- [ ] Check for Updates is greyed out.
- [ ] Closing the console's window quits the app ("Stopping…" for a moment), and Activity
      Monitor shows no `dj-engine` afterwards.
- [ ] If `dj-engine` is ended in Activity Monitor, the window says the music engine stopped,
      with Restart and Quit; Restart continues the set.
- [ ] WebKit's frozen frames of the show look like Chromium's (run both projects one after the
      other: each Playwright run empties `test-results/`).
- [ ] WebKit's `3-transition.png` (console flow, after a crash and resume): the caption names
      the two tracks by id (`0791f99d → 34a73be3`) where the songs' names would read better,
      "Next mix" counts down 1:17 while "Mixing · Echo out" is shown, the BPM reads "— BPM",
      and the two Skip notices stack over the lower left of the landscape. Compare with
      Chromium's frame of the same step before calling any of it a WebKit fault.
- [ ] A build configured for updates (`docs/release/updates.md`): Check for Updates is
      enabled, and Sparkle's own window offers the update and installs it on quit.

## M10: the personal app (owner request)

Build it with `scripts/app --personal`, then
`DJ_HOME=$PWD/target/app-home-personal open -n "target/app/dj Personal.app"`.

- [ ] Finder shows "dj Personal" beside "dj" in `target/app/`; the Dock and the menu bar name
      "dj Personal"; both apps can be open at once.
- [ ] About dj Personal reads "Personal build — not for distribution. It may use research-only
      models." under the build line.
- [ ] The Health sheet opens with a "This build" panel: "Personal build — not for distribution"
      and the sentence under it. The sellable app's Health has no such panel.
- [ ] Check for Updates is greyed out in the personal app, even when it was built with
      `DJ_UPDATE_FEED_URL` and `DJ_UPDATE_PUBLIC_KEY` set.

## M10: what the show draws from the engine (SH-10)

Frames: `cd ui && npm run build:kit && npx playwright test e2e/engineparts.spec.ts`, then
`ui/test-results/screens/show/sh10-*.png`; or open `#/mock/show?story=edm&at=33&hold=1` (and
`story=pop`, `stems`, `loop`) in a kit build.

- [ ] The sung thread (`sh10-edm-sung-*`): on a song with stems the spine is already the vocals'
      yellow; is the thread readable as "a line is sung here" on top of it, or does it vanish
      into the yellow? Is it too bright where the vocals are loud?
- [ ] The four zones (`sh10-edm-*`, `sh10-stems-*`): can the drums, other and bass zones be told
      apart, and from a song drawn in three bands beside it in a blend?
- [ ] The words ahead (`sh10-edm-drop-ahead-*`, `sh10-pop-hook-ahead-*`): are "drop", "build"
      and "hook" at the road's right edge noticed before they arrive, at 3 m from a TV?
- [ ] The loop (`sh10-loop-*`): does the looped bar read as the same bar coming again? The
      repeat marks ("↻ 3 of 4") sit at the right edge over the incoming song's ridges and are
      small and muted: are they legible there? The bar number of the looped bar (77) shows
      once a pass: is that clear or confusing?
- [ ] The mix panel with a loop (`sh10-now-loop-pass-2-*`): is "A repeats 4 beats · 2 of 4"
      read in the time a pass takes (about 2 s)?
- [ ] The library's quiet line while songs are still analysed and stems separate: one line,
      or too much to take in?

### Second half: audition, teases and mashups, brake and reverb

Frames as above (`story=tease`, `mashup`, `brake`, `wash`); the inspector's with
`npx playwright test e2e/inspector.spec.ts -g "frozen frames"` (`inspector-auditioned-*`,
`inspector-repaired-*`), or `?story=echo&at=150&hold=1&moments=1&inspect=auditioned` (and
`inspect=repaired`).

- [ ] The inspector's four columns at 1280 × 720 (`inspector-repaired-1280x720-end`): can
      Predicted, Auditioned and Measured be compared at a glance, or is it a wall of numbers?
      Is the repair line ("Repaired: the first pick failed (vocal cut mid-line); leaving later
      passed (2 renders).") understood by someone who has not read ADR 0034?
- [ ] The tease (`sh10-tease-*`): does the second road to the right read as "a taste of the
      next song", or as a glitch? It leaves after four bars: is its end clear? Its spine is
      flat (no vocal): does that read as "without its vocal"?
- [ ] The mashup (`sh10-mashup-passage-*`): does the golden spine over edm's terrain read as
      one landscape with the voice of one song and the body of the other, or as two songs
      fighting? The caption names both titles and the mix's titles beside it are cut short
      ("pop_ho…") at 1440 × 900: is it still readable?
- [ ] The mix panel over the mashup (`sh10-now-mashup-passage-*`): its curves name the voice's
      fader "B voice fader": clear?
- [ ] The brake (`sh10-brake-*`): the ridges spread out over the last two beats before the cut
      and stop: does it read as the song slowing down, or is it too short (about 1 s) to see
      at all?
- [ ] The reverb wash (`sh10-wash-in-*`): the near ridges have wider, fainter edges than the
      far ones: does it read as the song dissolving, or just as blur? Is the difference between
      a washed and a dry ridge visible on a TV across the room?

## M10: techniques in words and the style slider (SH-10, third part)

Frames: `npm run build:kit`, then `npx playwright test e2e/engineparts.spec.ts -g "third part"`
(`sh10-words-*` in `test-results/screens/show/`) and `npx playwright test e2e/controls.spec.ts
-g "style slider"` (`style-*`). Live: `scripts/console --test`.

- [ ] The why caption before a tease (`sh10-words-why-tease-*`): "Tease and recall: 4 bars of
      the next song's hook without its voice, 16 bars ahead" on one line at 1280 × 720. Is it
      read in the six seconds it shows? Is "this song" and "the next song" clear without the
      titles?
- [ ] The why caption of the echo, the mashup, the wash and the brake: do the phrases ("a
      ½-beat echo ringing 1 bar", "the next song's voice over this song's music for 8 bars",
      "this song washed out over 8 beats", "Brake to a stop: over 2 beats") say what the room
      will hear? Is "Brake to a stop: over 2 beats" too terse?
- [ ] The mix panel's line under the technique (`sh10-words-mix-*`): small and muted under the
      name, above the loop line when both show; "B's voice over A's music for 8 bars" against
      the panel's A and B.
- [ ] The gate's arch label and the Up next card name the parameter form ("Vocal echo out",
      "Brake to a stop", "Spin-back") where it differs from the family; does the gate label
      stay legible on the road (`sh10-words-mix-wash-*`: "Reverb wash" over the ridges)?
- [ ] The inspector (`sh10-words-inspect-*`): the lead says "… · next · style 0.50"; under the
      intent, a second sentence says what was chosen. Do the two sentences read as one
      thought or as a repeat?
- [ ] The style slider in the cluster (`style-0.50-1440x900.png`, `style-0.70-1440x900.png`):
      "Style", the track with "regular" and "funky" in 11 px under its ends, the value in
      tabular digits. Are the end words legible on a laptop? Is the focus outline around the
      track (yellow) clear, and does the thumb read as the accent?
- [ ] Beside the inspector at 1280 × 720 (`style-inspector-1280x720.png`): the word "Style" is
      dropped to keep one row. Since SH-11 the toasts and the rate card stand above the
      cluster there (`sh11-toast-beside-inspector-1280x720.png`), not over it.
- [ ] Drag the slider in the live console: the value follows the thumb, nothing is sent until it
      is let go (one "Style" toast), and the value stays where it was let go while the status
      catches up (no jump back).
- [ ] The display (`#/display`) shows no slider, no style and no technique words other than the
      gate's and the captions'.

## M10: the licence in the app (RL-08)

Build both: `scripts/app` and `scripts/app --licence-check --out target/app-licence`. Run each
with `DJ_HOME` under `target/`.

- [ ] The default app: no "Add Licence File…" in the app menu, nothing about a licence in About,
      no Licence panel in Health.
- [ ] The licence-check app: the app menu has "Add Licence File…" under Check for Updates;
      About shows "Trial: 14 days left." under the build line.
- [ ] Add Licence File… opens a file panel ("Add"); choosing any text file shows a sheet over
      the console, "The licence file was not added", with the engine's reason and the trial's
      line; Cancel in the panel shows nothing.
- [ ] Health, in that app and in a browser: a "Licence" panel between Ratings and Licences with
      the trial's line and "Add a licence file…", which opens the system panel; the answer
      appears under the button.

## M10: toasts and the result chip over the show (WebKit e2e flake)

Over the live show (`scripts/console --test`), press Skip twice and watch the bottom left.

- [ ] The two Skip toasts stack above the rate card (and above the result chip when it shows),
      never over the card's "Rate" pill or its open card; they cover the Mixing panel's lower
      part for their six seconds, as the corner's toasts did.
- [ ] As the transition ends, the result chip appears above the rate card and the card does not
      move; with the card open, Good and Bad stay where they were.
- [ ] With the Library or Set log open, a toast (Play next from the library) shows in the
      bottom-left corner over the sheet, as before.

## M10: the show, proved (SH-11)

Frames: `npm run build:kit`, then `npx playwright test e2e/proof.spec.ts` (`sh11-*` in
`test-results/screens/show/`: the look book with the console's words at 1280 × 720,
1440 × 900 and 1728 × 1117 at pixel ratio 2, a mashup, a tease, the recorded roll into a
drop, the inspector over each) and `npx playwright test e2e/mockups.spec.ts` (every state of
the show, `screens/mockups/show-*.png`; or open `#/mock` in a kit build). Live:
`scripts/console --test`. Check on the DJ Mac's own screen and on the TV.

- [ ] The terrain reads as the music: a loud passage is taller than the intro
      (`sh11-quiet-intro-*` against `sh11-loud-hook-*`), a drop is visible coming
      (`sh11-drop-*`, 31 s and 16 bars ahead), and a roll's repeats show as the same ridges
      arriving again, ever closer (`sh11-roll-in-*`).
- [ ] The glow after ten minutes of the live show, full screen: pleasant, or tiring?
- [ ] The pulse at the now line feels on the beat at 124 and at 170 BPM, with the sync offset
      of M9 set as on the night; with Reduce Motion on (System Settings, Accessibility,
      Display) there is no pulse and the inspector appears without sliding.
- [ ] A blend's two terrains are tellable apart at 25, 50 and 75 % (`sh11-blend-*`), and the
      mashup's golden spine reads as the other song's voice (`sh11-mashup-passage-*`).
- [ ] Captions at a glance from across the room: "Mixing · Long blend, bass swap · bar 9 of
      16", "Voice of … · music of … · bar 5 of 16" (the second song's name is cut with an
      ellipsis at 1440 × 900), "Mixing · Roll into a drop · bar 1 of 1".
- [ ] Nothing shimmers: the far field and the 170 BPM song's sixteenth lines while the show
      runs (not only in frozen frames).
- [ ] The roll's words six seconds ahead: only the nearest repeat mark ("↻ 2 of 4") stays at
      the gate's right post (the farther ones and "verse" are left out so no two words lie
      over each other); inside the roll, "verse" with "↻ 3 of 4" just under it
      (`sh11-roll-in-*`): legible, or a smudge?
- [ ] The mix panel's roll line "A rolls 2 beats down to half a beat · 2 of 4": does it say
      what the room hears?
- [ ] What Chrome does with the show's window covered by another window but not hidden
      (frames, and the audio: `xruns` stays 0 in Health).
- [ ] Beside the inspector (1280 × 720, `sh11-toast-beside-inspector-1280x720.png`): the
      toasts and the rate card now stand above the controls; whether they lie badly over the
      mix panel there.
- [ ] With VoiceOver on: the "Next mix" timer stays silent; "Next mix in 30 seconds, into …"
      is spoken once and "… 10 seconds …" once before each mix; the progress bar reads its
      position, the song's length and where the mix starts.

## M10: the link caption (SH-10, TX-11)

Frames: `ui/test-results/screens/show/sh10-link-*-{1280x720,1440x900,1728x1117}.png` (from
`e2e/proof.spec.ts`) and `screens/mockups/show-link-*.png`; hand-made links with invented
words over the blend story, 11 s before the gate.

- [ ] "Both say ‘night’", "Two from Northern Lamps", "A run from the 1980s", "Key lift +2
      semitones (1m → 3m)", "A change: slower and fewer drums": read from across the room,
      and does each say why the next song came without explaining too much?
- [ ] The five-word line ("Both say ‘midnight’, ‘summer’, ‘city’, ‘lights’ and ‘forever’")
      at 1280 × 720: too long a caption for a glance?
- [ ] The typographic quotes (‘ ’) in the caption's face beside the straight apostrophes
      elsewhere ("song's").
- [ ] The order: the why caption for 6 s, then the link for 6 s, then nothing until the
      gate. Does the link come too late, or should it come with the choice (the Up next card)?
- [ ] On the room display (`#/display`), with a real set that plays a link: the caption
      shows and changes without a jump.
