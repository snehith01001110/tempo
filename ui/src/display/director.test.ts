import { type DirectorInput, direct, schedule } from "./director.ts";

const base: DirectorInput = {
  library: "ready",
  playing: true,
  t: 0,
  running: null,
  last: null,
  next: { start_s: 100 },
  hasCandidates: true,
  recipeSince: null,
  silenceMs: 50,
};

test("a normal transition: solo, the five reveal steps, mix, settle, solo", () => {
  const seen: string[] = [];
  for (let t = 50; t < 140; t += 0.5) {
    const running = t >= 100 ? { start_s: 100, end_s: 116 } : null;
    const d = direct({
      ...base,
      t,
      running,
      next: t < 100 ? { start_s: 100 } : { start_s: 300 },
      last: t >= 116 ? { end_s: 116 } : null,
    });
    const name = d.step ? `${d.scene}:${d.step}` : d.scene;
    if (seen.at(-1) !== name) seen.push(name);
  }
  expect(seen).toEqual([
    "solo",
    "reveal:candidates",
    "reveal:lock",
    "reveal:align",
    "reveal:plan",
    "reveal:hold",
    "mix",
    "settle",
    "solo",
  ]);
});

test("no shortlist (a request, a skip): no candidates or lock", () => {
  const steps = schedule(40, false, false).map((x) => x.step);
  expect(steps).toEqual(["align", "plan", "hold"]);
});

test("a short stay shortens every step in proportion, none under 1.5 s", () => {
  const steps = schedule(15, true, false);
  expect(steps.map((x) => x.step)).toEqual(["candidates", "lock", "align", "plan"]);
  for (const x of steps) expect(x.s).toBeGreaterThanOrEqual(1.5);
  // Under 8 s: Align and Plan together.
  expect(schedule(6, true, false)).toEqual([{ step: "plan", s: 6 }]);
});

test("a steering command during the reveal restarts it from Lock", () => {
  const d = direct({ ...base, t: 85, recipeSince: 84 });
  expect(d.scene).toBe("reveal");
  expect(d.step).toBe("lock");
});

test("no music, analysing, stopped; a long silence is lost", () => {
  expect(direct({ ...base, playing: false, library: "empty" }).scene).toBe("idle");
  expect(direct({ ...base, playing: false, library: "analysing" }).scene).toBe("analysing");
  expect(direct({ ...base, playing: false, library: "stopped" }).scene).toBe("stopped");
  expect(direct({ ...base, t: 10, silenceMs: 3500 }).lost).toBe(true);
});
