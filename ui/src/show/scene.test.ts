// The show as data (SH-02), on the recorded fixture songs: where ridges are, how two songs line
// up, how far they move aside, how tall each zone is, how much detail the far field has, and
// that the same input gives the same description.
import type { LaneKind, TransitionDetailView } from "../api/types.gen.ts";
import type { Visuals } from "../display/model.ts";
import type { Waveform } from "../waveform/data.ts";
import { fixtureVisuals, makeTransition, SONGS, songId, storyInput } from "./lookbook.ts";
import { groundY, project, type Viewport } from "./project.ts";
import {
  BARS_ONLY_S,
  BEATS_ONLY_S,
  describeScene,
  frozenAt,
  MAX_OFFSET,
  PULSE_BAR,
  PULSE_BEAT,
  type Ridge,
  type SceneInput,
} from "./scene.ts";

const v = fixtureVisuals();
const house = songId(v, SONGS.house);
const VIEW: Viewport = { width: 1440, height: 900 };

const solo = (t: number, over: Partial<SceneInput> = {}): SceneInput => ({
  t,
  visuals: v,
  playing: { track: house, position: 0, rate: 1, at: 0 },
  transitions: [],
  next: null,
  meterLufs: -12,
  levelLufs: -13,
  reduceMotion: false,
  ...over,
});

const blend = (unmatched = false) =>
  makeTransition(v, {
    template: "blend_bass_swap",
    into: unmatched ? SONGS.hiphop : SONGS.house48,
    fromBar: 73,
    bars: 16,
    matched: !unmatched,
  });

/** Sixteenth length of the house fixture at 124 BPM, s. */
const SIXTEENTH = 60 / 124 / 4;

test("a ridge that sounds at output time t is at the now line at t, within one sixteenth", () => {
  for (const t of [3.1, 47.77, 120.05]) {
    const scene = describeScene(solo(t));
    const nearest = scene.ridges.reduce((a, b) => (Math.abs(b.z) < Math.abs(a.z) ? b : a));
    expect(Math.abs(nearest.z)).toBeLessThanOrEqual(SIXTEENTH);
    // Drawn at that ridge's own output time, it is exactly on the now line.
    const there = describeScene(solo(nearest.u)).ridges.find(
      (r) => Math.abs(r.s - nearest.s) < 1e-9,
    );
    expect(there?.z).toBeCloseTo(0, 9);
    const at = describeScene(solo(nearest.u));
    const k = at.ridges.findIndex((r) => Math.abs(r.s - nearest.s) < 1e-9);
    const f = project(at, VIEW);
    expect(f.ridges.find((r) => r.source === k)?.baseY).toBeCloseTo(f.nowY, 6);
  }
});

/** Screen y of every bar line of deck `k`, by output time (ms). */
function barYs(input: SceneInput, track: string): Map<number, number> {
  const scene = describeScene(input);
  const k = scene.decks.findIndex((d) => d.track === track);
  const out = new Map<number, number>();
  for (const r of scene.ridges) {
    if (r.deck === k && r.kind === "bar" && r.z >= 0) out.set(r.u, groundY(VIEW, r.z));
  }
  return out;
}

test("two beat-matched decks have their bar lines within half a pixel; an unmatched pair does not", () => {
  for (const [unmatched, close] of [
    [false, true],
    [true, false],
  ] as const) {
    const tr = blend(unmatched);
    const input = storyInput(v, "blend", tr.start_s + 4, { unmatched });
    const a = [...barYs(input, tr.decks[0]?.track ?? "").values()];
    const b = [...barYs(input, tr.decks[1]?.track ?? "").values()];
    expect(a.length).toBeGreaterThan(2);
    expect(b.length).toBeGreaterThan(2);
    // For each bar line of the outgoing song, the nearest bar line of the incoming one.
    const gaps = a.map((y) => Math.min(...b.map((x) => Math.abs(x - y))));
    if (close) expect(Math.max(...gaps)).toBeLessThanOrEqual(0.5);
    else expect(Math.max(...gaps)).toBeGreaterThan(0.5);
  }
});

const offsetOf = (input: SceneInput, track: string, near: number) => {
  const scene = describeScene(input);
  const k = scene.decks.findIndex((d) => d.track === track);
  const r = scene.ridges
    .filter((x) => x.deck === k)
    .reduce<Ridge | null>(
      (a, x) => (!a || Math.abs(x.u - near) < Math.abs(a.u - near) ? x : a),
      null,
    );
  return r?.offset ?? null;
};

test("sideways offsets: 0 alone, ±1.2 road widths at no share, crossing in a blend, from the lanes only", () => {
  // Alone.
  const alone = describeScene(solo(50));
  expect(alone.ridges.every((r) => r.offset === 0)).toBe(true);
  const tr = blend();
  const [out, into] = [tr.decks[0]?.track ?? "", tr.decks[1]?.track ?? ""];
  // At the start of the blend the incoming song has no share: far right.
  const atStart = storyInput(v, "blend", tr.start_s + 0.001);
  expect(offsetOf(atStart, into, tr.start_s + 0.001)).toBeCloseTo(MAX_OFFSET, 1);
  expect(offsetOf(atStart, out, tr.start_s + 0.001)).toBeCloseTo(0, 1);
  // Near the end the outgoing song has almost none: far left.
  const nearEnd = storyInput(v, "blend", tr.end_s - 0.01);
  expect(offsetOf(nearEnd, out, tr.end_s - 0.01)).toBeLessThan(-MAX_OFFSET * 0.95);
  expect(Math.abs(offsetOf(nearEnd, into, tr.end_s - 0.01) ?? 9)).toBeLessThan(0.05);
  // Crossing: which song sits nearer the centre swaps during the blend.
  const nearer = (t: number) => {
    const i = storyInput(v, "blend", t);
    return Math.abs(offsetOf(i, out, t) ?? 9) < Math.abs(offsetOf(i, into, t) ?? 9) ? "out" : "in";
  };
  const span = tr.end_s - tr.start_s;
  expect(nearer(tr.start_s + span * 0.2)).toBe("out");
  expect(nearer(tr.start_s + span * 0.8)).toBe("in");
  // From the lanes only: silence the waveforms and nothing moves.
  const silent: Visuals = { details: v.details, waveforms: new Map() };
  const mid = tr.start_s + span * 0.4;
  const a = describeScene(storyInput(v, "blend", mid)).ridges.map((r) => r.offset);
  const b = describeScene(storyInput(silent, "blend", mid)).ridges.map((r) => r.offset);
  expect(b).toEqual(a);
});

/** A waveform with constant lanes of the given kinds and byte values. */
function flat(kinds: LaneKind[], value: number, seconds = 200): Waveform {
  const points = Math.round(seconds * 100);
  return {
    sampleRate: 48000,
    framesPerPoint: 480,
    points,
    lanes: kinds.map((kind) => ({ kind, data: new Uint8Array(points).fill(value) })),
  };
}

function withLanes(tr: TransitionDetailView, k: number, lanes: Record<string, number>) {
  const out = structuredClone(tr);
  const deck = out.decks[k];
  if (deck)
    deck.lanes = Object.entries(lanes).map(([param, value]) => ({
      param,
      points: [[0, value]] as Array<[number, number]>,
    }));
  return out;
}

test("a zone's height is its lane level times fader, band and stem gain; a muted stem is flat", () => {
  const tr = blend();
  const out = tr.decks[0]?.track ?? "";
  const t = tr.start_s - 5;
  // Bands: shoulders are LOW, the spine HIGH.
  const bands: Visuals = {
    details: v.details,
    waveforms: new Map([[out, flat(["low", "mid", "high"], 200)]]),
  };
  const shaped = withLanes(tr, 0, { gain: 0.8, eq_low: 0.5, eq_high: 0.25 });
  const input: SceneInput = {
    ...solo(t, { visuals: bands }),
    playing: null,
    transitions: [shaped],
  };
  const r = describeScene(input).ridges.find((x) => x.z >= 0);
  const level = 200 / 255;
  expect(r?.zones[3]).toBeCloseTo(level * 0.8 * 0.5, 6);
  expect(r?.zones[2]).toBeCloseTo(level * 0.8, 6);
  expect(r?.zones[1]).toBeCloseTo(level * 0.8, 6);
  expect(r?.zones[0]).toBeCloseTo(level * 0.8 * 0.25, 6);
  // Stems: four zones, a muted vocal stem is flat.
  const stems: Visuals = {
    details: v.details,
    waveforms: new Map([[out, flat(["drums", "bass", "vocals", "other"], 200)]]),
  };
  const muted = withLanes(tr, 0, { gain: 1, stem_vocals: 0, stem_bass: 0.5 });
  const scene = describeScene({ ...input, visuals: stems, transitions: [muted] });
  expect(scene.decks[0]?.zones).toEqual(["vocals", "drums", "other", "bass"]);
  const s = scene.ridges.find((x) => x.z >= 0);
  expect(s?.zones[0]).toBe(0);
  expect(s?.zones[1]).toBeCloseTo(level, 6);
  expect(s?.zones[2]).toBeCloseTo(level, 6);
  expect(s?.zones[3]).toBeCloseTo(level * 0.5, 6);
});

test("level of detail: no sixteenth beyond 12 s, only bar lines beyond 20 s", () => {
  for (const t of [10, 60, 100]) {
    const scene = describeScene(solo(t));
    expect(scene.ridges.some((r) => r.kind === "sixteenth" && r.z < BEATS_ONLY_S)).toBe(true);
    expect(scene.ridges.some((r) => r.kind === "beat" && r.z > BEATS_ONLY_S)).toBe(true);
    expect(scene.ridges.some((r) => r.kind === "bar" && r.z > BARS_ONLY_S)).toBe(true);
    for (const r of scene.ridges) {
      if (r.z > BEATS_ONLY_S) expect(r.kind).not.toBe("sixteenth");
      if (r.z > BARS_ONLY_S) expect(r.kind).toBe("bar");
    }
  }
});

test("ridges come far to near, and fade out behind the now line", () => {
  const scene = describeScene(solo(80));
  for (let i = 1; i < scene.ridges.length; i++) {
    expect(scene.ridges[i - 1]?.z ?? 0).toBeGreaterThanOrEqual(scene.ridges[i]?.z ?? 0);
  }
  expect(Math.min(...scene.ridges.map((r) => r.z))).toBeGreaterThan(-3);
  const behind = scene.ridges.filter((r) => r.z < 0 && r.kind === "bar");
  for (const r of behind) expect(r.brightness).toBeLessThan(1 + r.z / 3 + 1e-9);
});

test("the description is identical for the same input, and ?at=…&hold=1 selects it", () => {
  const at = frozenAt("?at=139.5&hold=1");
  expect(at).toEqual({ at: 139.5, hold: true });
  expect(frozenAt("?at=abc")).toEqual({ at: null, hold: false });
  expect(frozenAt("")).toEqual({ at: null, hold: false });
  const a = describeScene(storyInput(v, "blend", at.at ?? 0));
  const b = describeScene(storyInput(fixtureVisuals(), "blend", 139.5));
  expect(b).toEqual(a);
  expect(project(b, VIEW)).toEqual(project(a, VIEW));
  expect(a.t).toBe(139.5);
});

test("the gate stands where the next transition starts, with the bars until it", () => {
  const tr = blend();
  const scene = describeScene(storyInput(v, "blend", tr.start_s - 10));
  expect(scene.gate?.z).toBeCloseTo(10, 6);
  expect(scene.gate?.label).toBe("Long blend, bass swap");
  // 124 BPM: a bar is 1.936 s. 10 s before bar 73 is inside bar 67: bars 68 to 73 to go.
  expect(scene.gate?.barsUntil).toBe(6);
  expect(describeScene(storyInput(v, "blend", tr.start_s - 40)).gate).toBeNull();
});

test("the pulse kicks on the beat, harder on the bar, decays in 180 ms, and stops with Reduce Motion", () => {
  const d = v.details.get(house);
  const bar = d?.bars.find((b) => b.bar === 20)?.time_s ?? 0;
  const beat = d?.beats.find((b) => b > bar + 0.1) ?? 0;
  expect(describeScene(solo(bar)).pulse.kick).toBeCloseTo(PULSE_BAR, 6);
  expect(describeScene(solo(beat)).pulse.kick).toBeCloseTo(PULSE_BEAT, 6);
  expect(describeScene(solo(beat + 0.09)).pulse.kick).toBeCloseTo(PULSE_BEAT / 2, 6);
  expect(describeScene(solo(beat + 0.2)).pulse.kick).toBe(0);
  expect(describeScene(solo(bar, { reduceMotion: true })).pulse.kick).toBe(0);
});

test("above 150 BPM the pulse falls on beats 1 and 3 only", () => {
  // The hiphop fixture is analysed at 170 BPM.
  const hip = songId(v, SONGS.hiphop);
  const d = v.details.get(hip);
  const input = (t: number) => solo(t, { playing: { track: hip, position: 0, rate: 1, at: 0 } });
  const bar = d?.bars.find((b) => b.bar === 5)?.time_s ?? 0;
  const beats = (d?.beats ?? []).filter((b) => b >= bar - 1e-3).slice(0, 4);
  const kicks = beats.map((b) => describeScene(input(b)).pulse.kick);
  expect(kicks[0]).toBeGreaterThan(0);
  expect(kicks[1]).toBe(0);
  expect(kicks[2]).toBeGreaterThan(0);
  expect(kicks[3]).toBe(0);
});

test("bar numbers every four bars on the left, section names on the right", () => {
  const scene = describeScene(solo(100));
  const bars = scene.labels.filter((l) => l.kind === "bar");
  expect(bars.length).toBeGreaterThan(0);
  for (const l of bars) {
    expect((Number(l.text) - 1) % 4).toBe(0);
    expect(l.side).toBe("left");
  }
  // The full section after the quiet one starts at 108.4 s: the analysis labels it the drop
  // (AN-02), and the road names it so (SH-10); without a label it would say "full".
  const sec = scene.labels.find((l) => l.kind === "section");
  expect(sec?.text).toBe("drop");
  expect(sec?.side).toBe("right");
});
