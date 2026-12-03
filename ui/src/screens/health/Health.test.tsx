import { metrics } from "../../test/status.ts";
import { background, budgets, deviceValue, rows } from "./Health.tsx";

test("every number has a unit, and a sentence only when it is not fine", () => {
  const fine = rows(metrics());
  expect(fine.every((r) => r.problem === null)).toBe(true);
  expect(fine.find((r) => r.label.startsWith("Block render"))?.value).toBe("256 µs of 2666 µs");
  const bad = rows(metrics({ xruns: 2, ring_low_frames: 100, plan_errors: 1 }));
  expect(bad.filter((r) => r.problem !== null).map((r) => r.label)).toEqual([
    "Underruns",
    "Ring headroom (lowest, last second)",
    "Plan errors",
  ]);
});

test("the output device: its format, a conversion, and why it is closed", () => {
  expect(deviceValue(metrics())).toBe("48,000 Hz · 2 ch");
  expect(
    deviceValue(metrics({ device_rate_hz: 44100, device_resampled: true, device_reopens: 1 })),
  ).toBe("44,100 Hz · 2 ch · converted from the engine's rate · reopened 1 time");
  const closed = metrics({
    device_rate_hz: null,
    device_channels: null,
    device_error: "Sample rate 48000 Hz is not supported",
  });
  expect(deviceValue(closed)).toBe("closed");
  const row = rows(closed).find((r) => r.label === "Output device");
  expect(row?.problem).toContain("cannot be opened, so nothing plays: Sample rate 48000 Hz");
  // A recording from an engine that did not say: a dash, not an alarm.
  const old = { ...metrics() } as Partial<ReturnType<typeof metrics>>;
  delete old.device_rate_hz;
  delete old.device_error;
  expect(deviceValue(old as ReturnType<typeof metrics>)).toBe("—");
});

test("budgets as they stand: the render block against 25 %, the show against 6 and 17.5 ms", () => {
  const show = {
    drawP95: 3.2,
    frameP95: 16.7,
    level: "full",
    renderer: "webgl",
  };
  const ok = budgets(metrics({ render_max_us: 600 }), show);
  expect(ok.map((r) => r.label)).toEqual([
    "Render block, worst",
    "Show, draw time p95 (last 10 s)",
    "Show, frame interval p95 (last 10 s)",
    "Show, drawing quality",
  ]);
  expect(ok[0]?.value).toBe("600 µs · 23 % of the block (budget 25 %)");
  expect(ok.every((r) => r.problem === null)).toBe(true);
  const bad = budgets(metrics({ render_max_us: 900 }), {
    drawP95: 7.5,
    frameP95: 33.4,
    level: "ratio-1",
    renderer: "webgl",
  });
  expect(bad.filter((r) => r.problem !== null).length).toBe(4);
  // Nothing measured yet: a dash, never a made-up value; no engine numbers without a set.
  const none = budgets(null, {
    drawP95: null,
    frameP95: null,
    level: null,
    renderer: null,
  });
  expect(none.map((r) => r.value)).toEqual(["— (budget 6 ms)", "— (budget 17.5 ms)", "—"]);
});

test("what runs in the background, in a line", () => {
  const lib = {
    folder: "/m",
    message: null,
    without_beat_model: 0,
    pool: null,
    starts_after: null,
    starts_in_s: null,
    work: [],
    stems: null,
  };
  expect(background({ ...lib, state: "analysing", pending: 1 })).toBe(
    "Analysing the music folder: 1 track to go.",
  );
  expect(background({ ...lib, state: "ready", pending: null })).toBe(
    "Nothing: every track is analysed.",
  );
  // PF-03: the set plays while the rest of the folder is analysed.
  expect(background({ ...lib, state: "ready", pending: 2 })).toMatch(
    /^2 tracks are still being analysed; each joins the set when it is done\./,
  );
  // What the scheduler is doing (PF-07) follows the line, one job a row.
  const work = [{ what: "Measuring transitions", state: "running" }];
  expect(background({ ...lib, work, state: "ready", pending: null })).toBe(
    "The engine's heavy jobs, in order of right of way:",
  );
});
