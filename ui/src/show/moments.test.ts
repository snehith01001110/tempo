// The DJ's choices as moments (SH-05), on the recorded fixture songs, in the shape of M9's
// director tests: the sequence for an ordinary transition, a request, a skip, a plan that
// changes mid-way, and one with less than 8 s of warning. Then the effects drawn from lanes.
import {
  fixtureVisuals,
  MEASURED_OK,
  SONGS,
  songId,
  storyInput,
  storyTransition,
} from "./lookbook.ts";
import {
  CAPTION_S,
  checksOf,
  fromDetail,
  type MomentsInput,
  moments,
  SHORT_WARNING_S,
  TILES_S,
  WHY_LEAD_S,
  WHY_MAX_CHARS,
} from "./moments.ts";
import { describeScene, filterGain } from "./scene.ts";

const v = fixtureVisuals();
const blend = storyTransition(v, "blend");
const span = blend.end_s - blend.start_s;

/** The status around one transition at heard time t, the choice made at `since`. */
function at(t: number, over: Partial<MomentsInput> = {}, d = blend): MomentsInput {
  const done = { ...d, measured: MEASURED_OK };
  return {
    t,
    next: t < d.start_s ? fromDetail(d) : null,
    skip: null,
    running: t >= d.start_s && t < d.end_s ? fromDetail(d) : null,
    last: t >= d.end_s ? fromDetail(done) : null,
    recipeSince: d.start_s - 40,
    details: v.details,
    ...over,
  };
}

/** The names of the moments seen from `from` to `to`, each once in order. */
function sequence(from: number, to: number, over: (t: number) => Partial<MomentsInput>, d = blend) {
  const seen: string[] = [];
  for (let t = from; t < to; t += 0.25) {
    const m = moments(at(t, over(t), d));
    const parts = [
      m.tiles ? `tiles:${m.tiles.phase}` : null,
      m.caption ? `caption:${m.caption.kind}` : null,
      m.chip ? "chip" : null,
    ].filter(Boolean);
    const name = parts.length ? parts.join("+") : "-";
    if (seen.at(-1) !== name) seen.push(name);
  }
  return seen;
}

test("an ordinary transition: tiles rise, two sink, why 20 s before, mixing, the result chip", () => {
  const seq = sequence(blend.start_s - 45, blend.end_s + 10, () => ({}));
  expect(seq).toEqual([
    "-",
    "tiles:rise",
    "tiles:choose",
    "tiles:stay",
    "-",
    "caption:why",
    "-",
    "caption:mixing",
    "chip",
    "-",
  ]);
  // Three candidates, cheapest first; the chosen one stays.
  const tiles = moments(at(blend.start_s - 39)).tiles;
  expect(tiles?.tiles.length).toBe(Math.min(3, blend.shortlist.length));
  expect(tiles?.tiles.filter((x) => x.chosen)).toHaveLength(1);
  // Why: the technique, its length in bars, and where it leaves.
  const why = moments(at(blend.start_s - WHY_LEAD_S + 1)).caption;
  expect(why?.text).toMatch(/^Long blend, bass swap over 16 bars, leaving at bar 65/);
  expect(moments(at(blend.start_s - WHY_LEAD_S + CAPTION_S + 0.1)).caption).toBeNull();
  // Mixing: bar 5 of 16 a quarter in; the incoming share grows.
  const q = moments(at(blend.start_s + span * 0.26)).mixing;
  expect(q).toMatchObject({ bar: 5, of: 16 });
  const late = moments(at(blend.start_s + span * 0.9)).mixing;
  expect(late?.share).toBeGreaterThan(q?.share ?? 1);
  // The chip: the technique and the measured numbers in words.
  const chip = moments(at(blend.end_s + 1)).chip;
  expect(chip?.label).toBe("Long blend, bass swap");
  expect(chip?.checks).toEqual([
    { text: "level held", pass: true },
    { text: "beats 4 ms", pass: true },
  ]);
});

test("not the cheapest single step: the tiles say it was chosen for what follows", () => {
  const ranked = { ...blend, chosen_rank: 1 };
  const cheapest = { ...blend, chosen_rank: 0 };
  expect(moments(at(blend.start_s - 38, {}, ranked)).tiles?.note).toBe("chosen for what follows");
  expect(moments(at(blend.start_s - 38, {}, cheapest)).tiles?.note).toBeNull();
});

test("a request: one tile that says so, no candidates", () => {
  const req = { ...blend, cause: "request" as const };
  const tiles = moments(at(blend.start_s - 38, {}, req)).tiles;
  expect(tiles?.tiles).toHaveLength(1);
  expect(tiles?.tiles[0]?.chosen).toBe(true);
  expect(tiles?.note).toBe("Requested");
  expect(moments(at(blend.start_s - 38, {}, { ...blend, cause: "nudge" })).tiles?.note).toBe(
    "Host pick",
  );
});

test("a skip: no tiles, the skip caption counts down until the mix", () => {
  const skip = { ...blend, cause: "skip" as const };
  const seq = sequence(
    blend.start_s - 30,
    blend.end_s + 1,
    () => ({ skip: { sooner: false } }),
    skip,
  );
  expect(seq).toEqual(["caption:skip", "caption:mixing", "chip"]);
  const c = moments(at(blend.start_s - 12.2, { skip: { sooner: false } }, skip)).caption;
  expect(c?.text).toMatch(/^Skipping · Long blend, bass swap into house_48k_124 in 0:13$/);
  const sooner = moments(at(blend.start_s - 3, { skip: { sooner: true } }, skip)).caption;
  expect(sooner?.text).toMatch(/^Skipping sooner · .* in 0:03$/);
});

test("a plan that changes mid-way: the tiles again from the change, why after them", () => {
  const changed = blend.start_s - 15;
  const seq = sequence(blend.start_s - 45, blend.start_s, (t) => ({
    recipeSince: t < changed ? blend.start_s - 40 : changed,
  }));
  expect(seq).toEqual([
    "-",
    "tiles:rise",
    "tiles:choose",
    "tiles:stay",
    "-",
    // The usual why at -20 s, then the change: its tiles, and why once they are gone.
    "caption:why",
    "tiles:rise",
    "tiles:choose",
    "tiles:stay",
    "caption:why",
    "-",
  ]);
  const why = moments(at(changed + TILES_S + 0.5, { recipeSince: changed })).caption;
  expect(why?.kind).toBe("why");
});

test("less than 8 s of warning: no tiles, the caption at once until the mix", () => {
  const since = blend.start_s - (SHORT_WARNING_S - 2);
  const seq = sequence(since, blend.start_s + 1, () => ({ recipeSince: since }));
  expect(seq).toEqual(["caption:why", "caption:mixing"]);
});

test("checks in words: a dip and late beats are misses", () => {
  expect(checksOf({ ...MEASURED_OK, hole_lu: 4.06, beat_median_ms: 18.4 })).toEqual([
    { text: "level dipped 4.1 LU", pass: false },
    { text: "beats 18 ms", pass: false },
  ]);
  expect(checksOf(null)).toEqual([]);
});

test("an echo-out: fainter copies of the ridges trailing behind at the echo's spacing", () => {
  const echo = storyTransition(v, "echo");
  const house = songId(v, SONGS.house);
  const scene = describeScene(storyInput(v, "echo", echo.pivot_s - 0.5));
  const deck = scene.decks.findIndex((d) => d.track === house);
  const repeats = scene.ridges.filter((r) => r.deck === deck && r.echo > 0);
  expect(repeats.length).toBeGreaterThan(0);
  // Each repeat is fainter than the one before.
  const firstLine = repeats.filter((r) => r.s === repeats[0]?.s).sort((a, b) => a.echo - b.echo);
  for (let k = 1; k < firstLine.length; k++) {
    expect(firstLine[k]?.brightness ?? 1).toBeLessThan(firstLine[k - 1]?.brightness ?? 0);
    expect(firstLine[k]?.u ?? 0).toBeGreaterThan(firstLine[k - 1]?.u ?? 0);
  }
  // No repeats where the send is closed (a blend has none at all).
  expect(describeScene(storyInput(v, "blend", 100)).ridges.every((r) => r.echo === 0)).toBe(true);
});

test("a filter closes the zones: a high-pass takes the bass first, a low-pass the highs", () => {
  const deck = {
    ...blend.decks[0],
    lanes: [{ param: "hpf_hz", points: [[0, 1000]] as [number, number][] }],
  } as (typeof blend.decks)[0];
  expect(filterGain(deck, 1, 90)).toBeLessThan(0.01);
  expect(filterGain(deck, 1, 6000)).toBeGreaterThan(0.99);
  const lp = { ...deck, lanes: [{ param: "lpf_hz", points: [[0, 500]] as [number, number][] }] };
  expect(filterGain(lp, 1, 6000)).toBeLessThan(0.01);
  expect(filterGain(lp, 1, 90)).toBeGreaterThan(0.99);
  expect(filterGain({ ...deck, lanes: [] }, 1, 90)).toBe(1);
});

test("a cut lands: the now line's light across the road for one beat, none with Reduce Motion", () => {
  const cut = storyTransition(v, "cut");
  const on = describeScene(storyInput(v, "cut", cut.pivot_s + 0.05));
  expect(on.landing).toBeGreaterThan(0.8);
  expect(describeScene(storyInput(v, "cut", cut.pivot_s + 0.6)).landing).toBe(0);
  expect(describeScene(storyInput(v, "cut", cut.pivot_s - 0.1)).landing).toBe(0);
  const reduced = describeScene(storyInput(v, "cut", cut.pivot_s + 0.05, { reduceMotion: true }));
  expect(reduced.landing).toBe(0);
  expect(describeScene(storyInput(v, "blend", blend.pivot_s + 0.05)).landing).toBe(0);
});

test("techniques in words (SH-10): the why caption, the mixing caption, the chip and the gate say what was chosen", () => {
  const withParams = (
    template: typeof blend.template,
    params: Partial<typeof blend.spec.params>,
  ) => ({
    ...blend,
    template,
    spec: { ...blend.spec, template, params: { ...blend.spec.params, ...params } },
  });
  // A blend's swap point after its length; where it leaves stays last.
  const late = withParams("blend_bass_swap", { bass_swap: "late" });
  const why = (d: typeof blend) =>
    moments(at(d.start_s - WHY_LEAD_S + 1, {}, d)).caption?.text ?? "";
  expect(why(late)).toMatch(
    /^Long blend, bass swap over 16 bars: the bass swaps late, leaving at bar 65/,
  );
  // A tease says its own story and no overlap in bars; where it leaves gives way when the line
  // is full.
  const tease = withParams("tease_recall", {
    tease: { bars: 4, gap_bars: 16, hook_bar: 17, vocal: false },
  });
  expect(why(tease)).toBe(
    "Tease and recall: 4 bars of the next song's hook without its voice, 16 bars ahead",
  );
  for (const d of [late, tease]) expect(why(d).length).toBeLessThanOrEqual(WHY_MAX_CHARS);
  // A vocal-only echo-out is named so everywhere: caption, mixing, chip, gate.
  const vocal = withParams("echo_out", {
    echo: { delay_beats: 0.75, feedback: 0.5, tail_bars: 2, vocal_only: true },
  });
  expect(why(vocal)).toMatch(/^Vocal echo out over 16 bars: a ¾-beat echo ringing 2 bars/);
  expect(moments(at(vocal.start_s + 1, {}, vocal)).mixing?.technique).toBe("Vocal echo out");
  expect(moments(at(vocal.end_s + 1, {}, vocal)).chip?.label).toBe("Vocal echo out");
  const input = storyInput(v, "blend", vocal.start_s - 10);
  const scene = describeScene({
    ...input,
    transitions: input.transitions.map((x) => (x.id === vocal.id ? vocal : x)),
  });
  expect(scene.gate?.label).toBe("Vocal echo out");
  // Before the detail arrives: the family's name.
  const bare = { ...fromDetail(vocal), detail: null };
  expect(moments(at(vocal.start_s - WHY_LEAD_S + 1, { next: bare }, vocal)).caption?.text).toBe(
    "Echo out",
  );
});
