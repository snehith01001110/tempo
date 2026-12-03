// The set as a journey (SH-09), described from a recorded history: the committed feedback
// sample (ADR 0027 records of the fixture songs, `crates/dj-cli/tests/data/feedback-sample/`).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { TemplateKind, TrackView, Verdict } from "../api/types.gen.ts";
import { describeJourney, type JourneyStep, tickLabel } from "./journey.ts";
import { manySongs } from "./lookbook.ts";

const SAMPLE = join(
  import.meta.dirname,
  "..",
  "..",
  "..",
  "crates",
  "dj-cli",
  "tests",
  "data",
  "feedback-sample",
);

interface Rec {
  kind: string;
  id: string;
  from: TrackView;
  to: TrackView;
  spec: { template: TemplateKind };
  start_s: number;
}

/** The sample's played transitions, each with its host rating (the last one given). */
function recorded(): JourneyStep[] {
  const lines = (f: string) =>
    readFileSync(join(SAMPLE, f), "utf8")
      .split("\n")
      .filter((l) => l.trim() !== "")
      .map((l) => JSON.parse(l));
  const ratings = new Map<string, Verdict>();
  for (const r of lines("feedback.jsonl"))
    if (r.kind === "rating") ratings.set(r.transition, r.verdict);
  return (lines("transitions.jsonl") as Rec[])
    .filter((r) => r.kind === "transition")
    .map((r) => {
      const v = ratings.get(r.id);
      return {
        id: r.id,
        from: { id: r.from.id, name: r.from.name, title: r.from.title, artist: r.from.artist },
        to: { id: r.to.id, name: r.to.name, title: r.to.title, artist: r.to.artist },
        template: r.spec.template,
        start_s: r.start_s,
        rating: v ? { verdict: v } : null,
      };
    });
}

const ENERGY: Record<string, number> = {
  house_124_am: 0.63,
  drift_linear_122_126: 0.74,
  house_48k_124: 0.73,
  hiphop_85: 0.8,
};

test("from the recorded history: one segment per song, a tick per transition, in order", () => {
  const history = recorded();
  expect(history.length).toBe(4);
  const last = history[history.length - 1];
  if (!last) throw new Error("empty sample");
  const names = new Map<string, string>();
  for (const h of history) {
    names.set(h.from.id, h.from.name);
    names.set(h.to.id, h.to.name);
  }
  const j = describeJourney({
    // Newest first, as the set log serves it: the order is the journey's to make.
    played: [...history].reverse(),
    running: null,
    upcoming: [],
    playing: { track: last.to, position_s: 30, duration_s: 120 },
    energy: (id) => ENERGY[names.get(id) ?? ""] ?? null,
  });
  expect(j.segments.map((g) => g.track.name)).toEqual([
    "house_124_am",
    "drift_linear_122_126",
    "house_48k_124",
    "hiphop_85",
    "drift_linear_122_126",
  ]);
  expect(j.segments.map((g) => g.energy)).toEqual([0.63, 0.74, 0.73, 0.8, 0.74]);
  // Equal steps: five songs, each a fifth of the strip; ticks on the boundaries.
  expect(j.segments.map((g) => g.x1 - g.x0).every((w) => Math.abs(w - 0.2) < 1e-12)).toBe(true);
  expect(j.ticks.map((t) => t.x)).toEqual([0.2, 0.4, 0.6000000000000001, 0.8]);
  expect(j.ticks.map((t) => t.family)).toEqual(["echo", "echo", "echo", "echo"]);
  expect(j.ticks.map((t) => t.rating)).toEqual(["down", "up", "down", null]);
  expect(j.segments.map((g) => g.when)).toEqual(["played", "played", "played", "played", "now"]);
  // A quarter into the last song: 4.25 steps of 5.
  expect(j.position).toBeCloseTo(0.85, 12);
  expect(j.ticks[1]?.label).toBe("drift_linear_122_126 → house_48k_124 · Echo out · rated good");
  expect(j.ticks[3]?.label).toBe("hiphop_85 → drift_linear_122_126 · Echo out · not rated");
});

test("planned songs ahead, the running transition, unknown energy, and no rating ahead", () => {
  const h = recorded();
  const [a, b, c, d] = h;
  if (!a || !b || !c || !d) throw new Error("short sample");
  const j = describeJourney({
    played: [a, b],
    // Not rated yet while it runs.
    running: { ...c, rating: null },
    // The status may also list the running one among the planned: it is drawn once.
    upcoming: [c, { ...d, template: "blend_bass_swap", rating: { verdict: "up" } }],
    playing: { track: c.from, position_s: 100, duration_s: 100 },
    energy: () => null,
  });
  expect(j.segments.length).toBe(5);
  expect(j.ticks.map((t) => t.when)).toEqual(["played", "played", "now", "ahead"]);
  expect(j.ticks.map((t) => t.family)).toEqual(["echo", "echo", "echo", "blend"]);
  // A planned transition has no rating yet, whatever it carries.
  expect(j.ticks[3]?.rating).toBeNull();
  expect(j.ticks[3]?.label).toMatch(/· planned$/);
  expect(j.ticks[2]?.label).toMatch(/· mixing now$/);
  expect(j.segments.map((g) => g.when)).toEqual(["played", "played", "now", "ahead", "ahead"]);
  expect(j.segments.every((g) => g.energy === null)).toBe(true);
  // At the end of the playing song: on the running transition's tick.
  expect(j.position).toBeCloseTo(0.6, 12);
});

test("nothing played yet: the playing song alone; nothing at all: an empty strip", () => {
  const [a] = recorded();
  if (!a) throw new Error("empty sample");
  const alone = describeJourney({
    played: [],
    running: null,
    upcoming: [],
    playing: { track: a.from, position_s: null, duration_s: null },
    energy: () => 0.5,
  });
  expect(alone.segments.length).toBe(1);
  expect(alone.ticks).toEqual([]);
  expect(alone.position).toBe(0);
  expect(
    describeJourney({ played: [], running: null, upcoming: [], playing: null, energy: () => null }),
  ).toEqual({ segments: [], ticks: [], position: null });
});

test("thirty songs stay legible: each step over 40 px on a 1280 px window", () => {
  const steps = manySongs(30);
  const first = steps[0];
  const last = steps[19];
  if (!first || !last) throw new Error("short set");
  const input = {
    played: steps.slice(0, 20),
    running: null,
    upcoming: steps.slice(20),
    playing: { track: last.to, position_s: 10, duration_s: 100 },
    energy: () => 0.6,
  };
  const j = describeJourney(input);
  expect(j.segments.length).toBe(30);
  expect(j.ticks.length).toBe(29);
  const seg = j.segments[0];
  expect((1280 - 48) * ((seg?.x1 ?? 0) - (seg?.x0 ?? 0))).toBeGreaterThan(40);
  // Same input, same description.
  expect(describeJourney(input)).toEqual(j);
  expect(tickLabel(first, "played")).toMatch(/→/);
});
