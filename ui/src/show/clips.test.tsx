// SH-10's second half on recorded fixture songs: clips a transition adds (EN-02). A tease of the
// incoming song is a short road of its own to the right that leaves again; a song's vocal alone
// (a mashup) is a golden spine laid over the other song's terrain, whose own spine is flat, and
// the caption says whose voice and whose music.
import { clipFrames, fixtureVisuals, SONGS, songId, storyInput, storyMoments } from "./lookbook.ts";
import { clipPlays, describeScene, glance, MAX_OFFSET, STEM_ZONES } from "./scene.ts";

const v = fixtureVisuals();
const pop = songId(v, SONGS.pop);
const edm = songId(v, SONGS.edm);
const house = songId(v, SONGS.house);
const frames = new Map(clipFrames(v).map((f) => [f.name, f.at]));
const at = (name: string) => frames.get(name) ?? Number.NaN;

test("a clip plays only the stems it names; without stems, the mix if it names the drums", () => {
  expect(clipPlays(null, "vocals")).toBe(1);
  expect(clipPlays(["vocals"], "vocals")).toBe(1);
  expect(clipPlays(["vocals"], "drums")).toBe(0);
  expect(clipPlays(["drums", "bass", "other"], "vocals")).toBe(0);
  expect(clipPlays(["drums", "bass", "other"], "low")).toBe(1);
  expect(clipPlays(["vocals"], "low")).toBe(0);
});

test("a tease: its own road to the right, without its vocal, named where it starts", () => {
  const ahead = describeScene(storyInput(v, "tease", at("tease-ahead")));
  const k = ahead.decks.findIndex((d) => d.role === "tease");
  expect(ahead.decks[k]).toMatchObject({ track: pop, role: "tease", voice: false });
  expect(ahead.decks[k]?.sources).toEqual(["drums", "bass", "other"]);
  expect(ahead.decks[k]?.zones).toEqual(STEM_ZONES);
  // The song itself (its real entry later) is another deck.
  expect(ahead.decks.filter((d) => d.track === pop)).toHaveLength(2);
  const label = ahead.labels.find((l) => l.kind === "clip");
  expect(label).toMatchObject({ text: "tease", deck: k, side: "right" });
  expect(label?.z).toBeCloseTo(6, 3);

  const under = describeScene(storyInput(v, "tease", at("tease-in")));
  const j = under.decks.findIndex((d) => d.role === "tease");
  const h = under.decks.findIndex((d) => d.track === house);
  const near = under.ridges.filter((r) => r.deck === j && r.z >= 0 && r.z < 2 && r.echo === 0);
  expect(near.length).toBeGreaterThan(0);
  for (const r of near) {
    // To the right, under the song that plays (its share 0.6 against 1).
    expect(r.offset).toBeGreaterThan(0.3);
    expect(r.offset).toBeLessThan(MAX_OFFSET);
    // No vocal: the spine is flat; the rest of it stands.
    expect(r.zones[0]).toBe(0);
  }
  expect(Math.max(...near.map((r) => r.zones[1] + r.zones[2] + r.zones[3]))).toBeGreaterThan(0.1);
  for (const r of under.ridges.filter((x) => x.deck === h && x.z >= 0 && x.z < 2))
    expect(r.offset).toBeLessThanOrEqual(0);
  // The song that plays keeps the words: bar numbers are its own.
  for (const l of under.labels.filter((x) => x.kind === "bar")) expect(l.deck).toBe(h);
  expect(glance(storyInput(v, "tease", at("tease-in"))).lead?.track).toBe(house);

  // Gone again: nothing of it from the now line on, and the song alone in the middle.
  const gone = describeScene(storyInput(v, "tease", at("tease-gone")));
  const g = gone.decks.findIndex((d) => d.role === "tease");
  const gh = gone.decks.findIndex((d) => d.track === house);
  expect(gone.ridges.filter((r) => r.deck === g && r.z >= 0)).toEqual([]);
  for (const r of gone.ridges.filter((x) => x.deck === gh && x.z >= 0 && x.z < 2))
    expect(r.offset).toBe(0);
});

test("a mashup: one song's vocal as a golden spine over the other's terrain, its spine flat", () => {
  const input = storyInput(v, "mashup", at("mashup-passage"));
  const scene = describeScene(input);
  const k = scene.decks.findIndex((d) => d.voice);
  const e = scene.decks.findIndex((d) => d.track === edm);
  expect(scene.decks[k]).toMatchObject({ track: pop, role: "acapella", sources: ["vocals"] });
  const voice = scene.ridges.filter((r) => r.deck === k && r.z >= 0 && r.z < 4 && r.echo === 0);
  const body = scene.ridges.filter((r) => r.deck === e && r.z >= 0 && r.z < 4 && r.echo === 0);
  expect(voice.length).toBeGreaterThan(0);
  // The voice is the spine and nothing else; the body's spine is closed.
  for (const r of voice) expect([r.zones[1], r.zones[2], r.zones[3]]).toEqual([0, 0, 0]);
  expect(Math.max(...voice.map((r) => r.zones[0]))).toBeGreaterThan(0.2);
  for (const r of body) expect(r.zones[0]).toBe(0);
  expect(Math.max(...body.map((r) => r.zones[3]))).toBeGreaterThan(0.2);
  // Laid over it: the same sideways place, and its sung lines on the spine.
  for (const r of voice) {
    const under = body.find((b) => Math.abs(b.u - r.u) < 0.01);
    if (under) expect(r.offset).toBe(under.offset);
  }
  expect(voice.some((r) => r.sung > 0)).toBe(true);
  // The body keeps the words and the song strip.
  for (const l of scene.labels.filter((x) => x.kind === "bar")) expect(l.deck).toBe(e);
  expect(glance(input).lead?.track).toBe(edm);
  expect(glance(input).strip?.track).toBe(edm);
});

test("the caption says whose voice and whose music while the vocal sings, then mixes", () => {
  const m = storyMoments(v, "mashup");
  const during = m(at("mashup-passage"));
  expect(during.mixing?.voice).toEqual({
    voice: "pop_hook_first_118",
    music: "edm_drop_128",
  });
  expect(during.caption?.text).toBe(
    "Voice of pop_hook_first_118 · music of edm_drop_128 · bar 5 of 16",
  );
  const after = m(at("mashup-after"));
  expect(after.mixing?.voice).toBeNull();
  expect(after.caption?.text).toMatch(/^Mixing · bar 12 of 16$/);
  // Ahead of it, the gate stands where the passage starts.
  const ahead = describeScene(storyInput(v, "mashup", at("mashup-ahead")));
  expect(ahead.gate?.z).toBeCloseTo(5, 3);
  const word = ahead.labels.find((l) => l.kind === "clip");
  expect(word?.text).toBe("voice");
  // It starts on edm's second drop: the clip's word takes the place of the section's name.
  expect(ahead.labels.filter((l) => Math.abs(l.u - (word?.u ?? 0)) < 1)).toEqual([word]);
});

test("the description of a clip story is the same for the same input", () => {
  for (const name of ["tease-in", "mashup-passage"]) {
    const story = name.startsWith("tease") ? "tease" : "mashup";
    expect(describeScene(storyInput(v, story, at(name)))).toEqual(
      describeScene(storyInput(v, story, at(name))),
    );
  }
});
