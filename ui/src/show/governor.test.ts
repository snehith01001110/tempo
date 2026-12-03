import { CLEAN_MS, Governor, LEVELS, SLOW_RUN } from "./governor.ts";

/** Feeds `n` frames of `ms` each, starting at `t`; returns the time after them. */
function frames(g: Governor, n: number, ms: number, t: number): number {
  let now = t;
  for (let i = 0; i < n; i++) {
    now += ms;
    g.frame(ms, now);
  }
  return now;
}

test("30 slow frames in a row step down one level; 29 do not", () => {
  const g = new Governor(0);
  let t = frames(g, SLOW_RUN - 1, 25, 0);
  t = frames(g, 1, 16, t);
  expect(g.level).toBe(0);
  frames(g, SLOW_RUN, 25, t);
  expect(g.level).toBe(1);
  expect(g.quality.name).toBe("bloom-quarter");
});

test("the levels step down in the order of the specification, ending in Canvas 2D", () => {
  expect(LEVELS.map((l) => l.name)).toEqual([
    "full",
    "bloom-quarter",
    "ratio-1.5",
    "ratio-1",
    "30-fps",
    "canvas",
  ]);
  const g = new Governor(0);
  let t = 0;
  for (let i = 0; i < 10; i++) t = frames(g, SLOW_RUN, 50, t);
  expect(g.quality.renderer).toBe("canvas");
  expect(g.level).toBe(LEVELS.length - 1);
});

test("at 30 frames a second a 33 ms frame is not slow", () => {
  const g = new Governor(0, 4);
  frames(g, 100, 33.4, 0);
  expect(g.level).toBe(4);
});

test("an underrun steps down once; 20 s clean steps back up one level at a time", () => {
  const g = new Governor(0);
  let t = frames(g, 10, 16, 0);
  g.underrun(t);
  t = frames(g, 10, 16, t);
  expect(g.level).toBe(1);
  // Still within 20 s of the underrun: no step up.
  t = frames(g, Math.floor((CLEAN_MS - 1000) / 16), 16, t);
  expect(g.level).toBe(1);
  t = frames(g, Math.ceil(2000 / 16), 16, t);
  expect(g.level).toBe(0);
});

test("without WebGL the floor is Canvas 2D: it never steps back up", () => {
  const g = new Governor(0);
  g.noWebgl(0);
  frames(g, Math.ceil((CLEAN_MS * 3) / 16), 16, 0);
  expect(g.quality.renderer).toBe("canvas");
  g.force(0, 0);
  expect(g.quality.renderer).toBe("canvas");
});
