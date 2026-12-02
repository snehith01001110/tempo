import { readFileSync } from "node:fs";
import { join } from "node:path";
import { replaySocket } from "../api/mock.ts";
import { commands, ratings, recordedLibrary, recordedSet, statuses } from "./recording.ts";
import { checkAgainst, strictErrors } from "./strict-schema.ts";

const schema = JSON.parse(
  readFileSync(join(__dirname, "..", "..", "..", "schemas", "api.schema.json"), "utf8"),
);

test("every recorded status matches the schema exactly", () => {
  const all = statuses();
  expect(all.length).toBeGreaterThan(20);
  for (const [i, s] of all.entries()) {
    expect(checkAgainst(s, "StatusView", schema), `status ${i}`).toEqual([]);
  }
});

test("every recorded command and acknowledgement matches the schema exactly", () => {
  const all = commands();
  expect(all.length).toBeGreaterThanOrEqual(4);
  for (const { command, ack } of all) {
    expect(checkAgainst(ack, "Ack", schema)).toEqual([]);
    expect(
      checkAgainst(command, "ApiCommand", schema).filter((e) => !e.includes("missing")),
    ).toEqual([]);
  }
});

test("every recorded rating was accepted and matches the schema", () => {
  const all = ratings();
  expect(all.map((r) => r.feedback.verdict)).toEqual(["down", "up"]);
  for (const { feedback, ack } of all) {
    expect(ack.accepted, ack.message).toBe(true);
    expect(
      checkAgainst(feedback, "FeedbackCommand", schema).filter((e) => !e.includes("missing")),
    ).toEqual([]);
  }
  // The status shows each rating, on the running transition or the last one.
  const shown = statuses().flatMap((s) => [s.transition?.rating, s.last_transition?.rating]);
  expect(shown.some((r) => r?.verdict === "down")).toBe(true);
  expect(shown.some((r) => r?.verdict === "up")).toBe(true);
});

test("the recorded library matches the schema exactly", () => {
  expect(checkAgainst(recordedLibrary, "LibraryView", schema)).toEqual([]);
  expect(recordedLibrary.tracks.length).toBe(4);
});

test("the recording covers the states the screens need", () => {
  const all = statuses();
  expect(all.some((s) => s.requests.length >= 2)).toBe(true);
  expect(all.some((s) => s.transition !== null)).toBe(true);
  // During a transition the track playing keeps its position: the outgoing one until the
  // incoming one is heard, then the incoming one.
  expect(all.some((s) => s.transition !== null && s.playing?.position_s != null)).toBe(true);
  expect(new Set(all.map((s) => s.playing?.track.name)).size).toBeGreaterThanOrEqual(2);
  expect(commands().some((c) => !c.ack.accepted)).toBe(true);
});

test("the strict check catches a field added to or removed from the schema", () => {
  const s = statuses()[0];
  const withExtra = { ...s, brand_new: 1 };
  expect(checkAgainst(withExtra, "StatusView", schema)).toEqual([
    "$.brand_new: not in the schema (removed or renamed?)",
  ]);
  const { requests: _gone, ...missing } = s ?? {};
  expect(checkAgainst(missing, "StatusView", schema)).toEqual([
    "$.requests: missing (the recording predates it)",
  ]);
  const nested = structuredClone(s);
  if (nested?.playing) Reflect.deleteProperty(nested.playing, "duration_s");
  const errors = checkAgainst(nested, "StatusView", schema);
  expect(errors).toHaveLength(1);
  expect(errors[0]).toContain("$.playing.duration_s: missing (the recording predates it)");
  expect(strictErrors("x", { type: "integer" }, schema)).toEqual([
    "$: expected integer, got string",
  ]);
});

test("the replay socket plays the recording at its pace", () => {
  vi.useFakeTimers();
  try {
    const socket = replaySocket(recordedSet)("ws://mock");
    const got: number[] = [];
    socket.onmessage = (ev) => got.push(JSON.parse(ev.data).now_s);
    vi.advanceTimersByTime(1);
    expect(got).toHaveLength(1);
    vi.advanceTimersByTime(3000);
    expect(got.length).toBeGreaterThan(3);
    expect(got.length).toBeLessThan(12);
    socket.close();
    const before = got.length;
    vi.advanceTimersByTime(10_000);
    expect(got).toHaveLength(before);
  } finally {
    vi.useRealTimers();
  }
});
