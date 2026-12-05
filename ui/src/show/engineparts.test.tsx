// What the show draws from the engine's M10 work (SH-10), on recorded fixture songs: section
// names from the analysis's labels and its events ahead (AN-02, AN-04), the four-zone terrain of
// a song whose stems are ready (ST-04), its sung lines along the spine (AN-03, ST-06), and a
// loop's repeats on the road and in the mix panel (EN-01).
import { render, screen } from "@testing-library/react";
import type { StemsView, TrackDetailView } from "../api/types.gen.ts";
import { withStems } from "../host/visuals.tsx";
import { stemsLine } from "../screens/health/Health.tsx";
import { countLine, shapeText, vocalsText } from "../screens/library/Library.tsx";
import { status as makeStatus } from "../test/status.ts";
import type { Waveform } from "../waveform/data.ts";
import { Hud } from "./Hud.tsx";
import { hudOf } from "./hud.ts";
import {
  engineFrames,
  fixtureVisuals,
  proofFrames,
  SONGS,
  STORIES,
  showStates,
  songId,
  storyInput,
  storyTransition,
} from "./lookbook.ts";
import { MixPanel } from "./Panels.tsx";
import { project } from "./project.ts";
import {
  BAND_ZONES,
  describeScene,
  glance,
  jumpsOf,
  STEM_ZONES,
  sectionWord,
  warpPieces,
} from "./scene.ts";
import { loopsOf, loopWords } from "./upnext.ts";

const v = fixtureVisuals();
const edm = songId(v, SONGS.edm);
const house = songId(v, SONGS.house);
const edmDetail = v.details.get(edm) as TrackDetailView;
const frames = new Map(engineFrames(v).map((f) => [f.name, f.at]));
const at = (name: string) => frames.get(name) ?? Number.NaN;

test("section names come from the analysis's labels, else from the coarse role", () => {
  const labelled = edmDetail.sections.find((s) => s.label?.kind === "build");
  if (!labelled) throw new Error("no build in the recorded song");
  expect(sectionWord(labelled)).toBe("build");
  expect(sectionWord({ ...labelled, label: null, role: "high" })).toBe("full");
  // Ahead of the song alone: the build 4 s ahead at 41 s, the drop 10 s ahead at 50 s, each
  // named at the road's right edge where it starts.
  const build = describeScene(storyInput(v, "edm", at("edm-build-ahead"))).labels.find(
    (l) => l.text === "build",
  );
  expect(build?.side).toBe("right");
  expect(build?.u).toBeCloseTo(labelled.start_s, 3);
  const drop = describeScene(storyInput(v, "edm", at("edm-drop-ahead"))).labels.find(
    (l) => l.text === "drop",
  );
  const event = edmDetail.events.find((e) => e.kind === "drop");
  expect(drop?.u).toBeCloseTo(event?.start_s ?? Number.NaN, 1);
});

test("a hook is named where it starts, and the analysis's hook is its labelled sections", () => {
  const pop = v.details.get(songId(v, SONGS.pop)) as TrackDetailView;
  const hooks = pop.sections.filter((s) => s.label?.kind === "hook");
  expect(hooks.map((s) => s.start_bar)).toEqual([1, 17, 33]);
  expect(pop.hook?.occurrences.map((o) => o.start_bar)).toEqual([1, 17, 33]);
  const scene = describeScene(storyInput(v, "pop", at("pop-hook-ahead")));
  const hook = scene.labels.find((l) => l.kind === "section" && l.text === "hook");
  expect(hook?.u).toBeCloseTo(hooks[1]?.start_s ?? Number.NaN, 3);
  expect(shapeText(pop)).toBe("hook ×3, strongest from bar 33");
});

test("a song with stems is drawn in four zones, its vocals through its stem gain", () => {
  // The song with stems: vocals on the spine, drums, other, bass to the shoulders.
  const alone = describeScene(storyInput(v, "edm", at("edm-sung")));
  expect(alone.decks[0]?.zones).toEqual(STEM_ZONES);
  expect(alone.decks[0]?.stems).toBe(true);
  // In the blend into it the outgoing song keeps its three bands, the incoming one its stems,
  // and the incoming vocals are flat while their stem is closed at the start.
  const tr = storyTransition(v, "stems");
  const start = describeScene(storyInput(v, "stems", tr.start_s + 0.05));
  const k = start.decks.findIndex((d) => d.track === edm);
  expect(start.decks.find((d) => d.track === house)?.zones).toEqual(BAND_ZONES);
  expect(start.decks[k]?.zones).toEqual(STEM_ZONES);
  const near = start.ridges.filter((r) => r.deck === k && r.echo === 0 && r.z >= 0 && r.z < 0.3);
  expect(near.length).toBeGreaterThan(0);
  for (const r of near) expect(r.zones[0]).toBeLessThan(0.05);
  const later = describeScene(storyInput(v, "stems", tr.pivot_s + 0.5));
  const k2 = later.decks.findIndex((d) => d.track === edm);
  expect(
    Math.max(
      ...later.ridges.filter((r) => r.deck === k2 && r.z >= 0 && r.z < 2).map((r) => r.zones[0]),
    ),
  ).toBeGreaterThan(0.2);
});

test("the waveform takes the stem lanes only when their points match the mix's", () => {
  const mix: Waveform = {
    sampleRate: 48_000,
    framesPerPoint: 256,
    points: 3,
    lanes: [{ kind: "low", data: new Uint8Array(3) }],
  };
  const stems: Waveform = { ...mix, lanes: [{ kind: "vocals", data: new Uint8Array(3) }] };
  expect(withStems(mix, stems).lanes.map((l) => l.kind)).toEqual(["low", "vocals"]);
  expect(withStems(mix, { ...stems, points: 4 })).toBe(mix);
  expect(withStems(mix, null)).toBe(mix);
});

test("sung lines: ridges inside a vocal line carry the voice; a thread joins them on the spine", () => {
  const lines = edmDetail.vocals?.lines ?? [];
  expect(edmDetail.vocals?.source).toBe("stems");
  expect(lines.length).toBe(6);
  const t = at("edm-sung");
  const scene = describeScene(storyInput(v, "edm", t));
  const inside = (s: number) => lines.some(([a, b]) => s >= a && s < b);
  const own = scene.ridges.filter((r) => r.echo === 0);
  expect(own.some((r) => r.sung > 0)).toBe(true);
  for (const r of own) expect(r.sung > 0).toBe(inside(r.s));
  // Projected: a thread on every sung ridge after the first of a run, none elsewhere.
  const frame = project(scene, { width: 1440, height: 900 });
  const threads = frame.ridges.filter((r) => r.thread !== null);
  expect(threads.length).toBeGreaterThan(10);
  for (const r of threads) expect(inside(scene.ridges[r.source]?.s ?? -1)).toBe(true);
  // A song whose vocals are unknown has none.
  const plain = describeScene(storyInput(v, "blend", 72));
  expect(plain.ridges.every((r) => r.sung === 0)).toBe(true);
});

test("a warp's jumps split it into stretches; a loop's passes are counted", () => {
  const tr = storyTransition(v, "loop");
  const warp = tr.decks[0]?.warp ?? [];
  expect(warpPieces(warp)).toHaveLength(4);
  const jumps = jumpsOf(warp);
  expect(jumps.map((j) => [j.pass, j.passes])).toEqual([
    [2, 4],
    [3, 4],
    [4, 4],
  ]);
  expect(
    jumpsOf([
      [0, 0],
      [10, 10],
    ]),
  ).toEqual([]);
});

test("a loop: the same ridges arrive again, with a repeat mark at each seam", () => {
  const tr = storyTransition(v, "loop");
  const jumps = jumpsOf(tr.decks[0]?.warp ?? []);
  const first = jumps[0];
  if (!first) throw new Error("no loop");
  const scene = describeScene(storyInput(v, "loop", at("loop-ahead")));
  const k = scene.decks.findIndex((d) => d.track === house);
  // The looped bar's first beat sounds four times ahead: once in play, then at every seam.
  const bar = scene.ridges.filter(
    (r) => r.deck === k && r.echo === 0 && Math.abs(r.s - first.to) < 1e-6,
  );
  expect(bar.map((r) => r.u).sort((a, b) => a - b)).toHaveLength(4);
  const marks = scene.labels.filter((l) => l.kind === "repeat");
  expect(marks.map((l) => l.text)).toEqual(["↻ 4 of 4", "↻ 3 of 4", "↻ 2 of 4"]);
  for (const m of marks) expect(m.side).toBe("right");
  expect(marks.map((m) => m.u).sort((a, b) => a - b)).toEqual(jumps.map((j) => j.u));
  // The song keeps its place: the song time under the now line steps back at each seam.
  const before = glance(storyInput(v, "loop", first.u - 0.01)).lead;
  const after = glance(storyInput(v, "loop", first.u + 0.01)).lead;
  expect(before?.track).toBe(house);
  expect((after?.position ?? 0) - (before?.position ?? 0)).toBeLessThan(-1);
});

test("the mix panel says which song loops and which pass plays", () => {
  const tr = storyTransition(v, "loop");
  expect(loopsOf(tr)).toHaveLength(1);
  expect(loopWords(tr, tr.start_s)).toBe("A repeats 4 beats ×4");
  expect(loopWords(tr, at("loop-pass-2"))).toBe("A repeats 4 beats · 2 of 4");
  expect(loopWords(tr, at("loop-pass-4"))).toBe("A repeats 4 beats · 4 of 4");
  expect(loopWords(storyTransition(v, "blend"), tr.start_s)).toBeNull();
  render(<MixPanel d={tr} t={at("loop-pass-2")} opacity={1} name={(id) => id.slice(0, 6)} />);
  expect(screen.getByRole("region", { name: "The mix" })).toHaveTextContent(
    "A repeats 4 beats · 2 of 4",
  );
});

test("the recorded roll into a drop (SH-11): its repeats shrink, and the words say so", () => {
  const tr = storyTransition(v, "roll");
  expect(tr.template).toBe("roll_drop");
  const roll = new Map(proofFrames(v).map((f) => [f.name, f.at]));
  const [run] = loopsOf(tr);
  expect(run?.passes).toBe(4);
  expect([run?.beats, run?.lastBeats]).toEqual([2, 0.5]);
  expect(loopWords(tr, tr.start_s - 5)).toBe("A rolls 2 beats down to half a beat ×4");
  expect(loopWords(tr, roll.get("roll-in") ?? 0)).toBe(
    "A rolls 2 beats down to half a beat · 2 of 4",
  );
  // Done with the drop: the last pass is half a beat, not the first's two.
  expect(loopWords(tr, tr.pivot_s + 0.05)).toBe("A rolls 2 beats down to half a beat ×4");
  // The story plays the outgoing song where its deck has it: the drop lands on the incoming
  // song's recorded entry.
  const before = glance(storyInput(v, "roll", tr.start_s - 0.01)).lead;
  expect(before?.track).toBe(tr.from);
  expect(before?.position).toBeCloseTo(tr.spec.outgoing_s - 1.4117 - 0.01, 1);
  const after = glance(storyInput(v, "roll", (roll.get("roll-drop") ?? 0) + 0.2)).lead;
  expect(after?.track).toBe(tr.to);
  expect(after?.position).toBeCloseTo(tr.spec.incoming_s + 0.27, 1);
  // Inside its last, quarter-second passes the song still plays at its own speed: the title
  // block knows its tempo.
  for (const dt of [0.8, 1.1, 1.3])
    expect(glance(storyInput(v, "roll", tr.start_s + dt)).lead?.rate).toBeCloseTo(1, 3);
  // Six seconds ahead its three repeat marks and a section's name lie within 0.7 s of each
  // other: drawn, only the nearest stays, and no two words touch.
  const scene = describeScene(storyInput(v, "roll", roll.get("roll-ahead") ?? 0));
  expect(scene.labels.filter((l) => l.side === "right").map((l) => l.text)).toEqual([
    "verse",
    "↻ 4 of 4",
    "↻ 3 of 4",
    "↻ 2 of 4",
  ]);
  for (const size of [
    { width: 1280, height: 720 },
    { width: 1728, height: 1117 },
  ]) {
    const right = project(scene, size).labels.filter((l) => l.align === "left");
    expect(right.map((l) => l.text)).toEqual(["↻ 2 of 4"]);
  }
});

test("the mock-ups route lists every state of the show once (SH-11)", () => {
  const states = showStates(v);
  const names = states.map((x) => x.name);
  expect(new Set(names).size).toBe(names.length);
  for (const want of [
    "loud-hook",
    "blend-50",
    "cut-on",
    "mashup-passage",
    "tease-in",
    "roll-in",
    "brake-in",
    "why-tease",
    "skip-pending",
    "reduce-motion",
    "still-lost",
    "sheet-health",
    "inspect-auditioned",
  ])
    expect(names).toContain(want);
  for (const st of states) {
    const q = new URLSearchParams(st.query);
    expect(STORIES).toContain(q.get("story"));
    expect(Number.isFinite(Number(q.get("at")))).toBe(true);
  }
});

test("the title block says when a song's stems are ready", () => {
  const input = storyInput(v, "edm", at("edm-sung"));
  const m = hudOf(glance(input), v, { t: input.t, next: null, fallback: null });
  expect(m.stems).toBe(true);
  render(<Hud model={m} />);
  expect(screen.getByRole("region", { name: "Now playing" })).toHaveTextContent("stems");
  const plain = storyInput(v, "blend", 20);
  expect(hudOf(glance(plain), v, { t: 20, next: null, fallback: null }).stems).toBe(false);
});

test("the library and health say where the stems and the analysis stand", () => {
  const stems: StemsView = {
    separator: "htdemucs:1",
    note: null,
    ready: 7,
    total: 107,
    separating: { id: "x", name: "a_file", title: "A Song", artist: "Someone" },
    cache_bytes: 1,
    full: false,
  };
  const lib = { ...makeStatus().library, state: "ready" as const, pending: 12, pool: 95, stems };
  expect(countLine(107, 107, lib)).toBe(
    "107 playable tracks · 95 in the set · 12 still being analysed · stems 7 of 107, separating Someone – A Song",
  );
  expect(countLine(107, 107, { ...lib, pending: 0, stems: { ...stems, separating: null } })).toBe(
    "107 playable tracks · stems 7 of 107",
  );
  expect(stemsLine(lib)).toBe(
    "Stems by htdemucs:1: 7 of 107 songs ready; separating Someone – A Song now.",
  );
  expect(
    stemsLine({ ...lib, stems: { ...stems, separator: null, note: "no separator in this build" } }),
  ).toBe("Stems: none. no separator in this build");
  expect(vocalsText(edmDetail)).toMatch(/^6 lines · sung \d+ % \(from its stems\)$/);
  expect(vocalsText({ ...edmDetail, vocals: null })).toBe("unknown");
  expect(vocalsText({ ...edmDetail, vocals: { source: "system", lines: [] } })).toBe(
    "no voice heard (from the system's analysis)",
  );
  expect(shapeText(edmDetail)).toBe(
    "breakdown 8 bars · build 8 bars · drop at bar 32 · breakdown 8 bars · drop at bar 55",
  );
});
