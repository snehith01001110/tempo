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

## Consequences

- `AGENTS.md`'s host UI rule names this ADR: the display route keeps ADR 0030's rule; the show
  carries the controls.
- The M9 mock-ups (`#/mock/<scene>`) stay until the show's own frozen frames replace them
  (SH-11). Display tests that hold on to roles and names are kept or changed with a reason in
  the same commit (SH-04).
- What only eyes can judge is on `docs/ui/visual-checklist.md` under M10.
- The pulse limits are tested in the browser (SH-03): the region's size, and that no pixel
  outside it changes between a frame on the beat and one 90 ms later by more than the
  terrain's travel explains.
