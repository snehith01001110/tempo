import type { TrackDetailView } from "../api/types.gen.ts";
import { laneAt, parseWaveform, steady, warped } from "./data.ts";
import { columns, gridLines, timeAtX, xAtTime } from "./render.ts";

function bytes(points: number, lanes: number[][]): ArrayBuffer {
  const b = new Uint8Array(21 + lanes.length + lanes.length * points);
  b.set([..."DJWF"].map((c) => c.charCodeAt(0)));
  const v = new DataView(b.buffer);
  v.setUint32(4, 1, true);
  v.setUint32(8, 48000, true);
  v.setUint32(12, 480, true); // 100 points a second
  v.setUint32(16, points, true);
  b[20] = lanes.length;
  lanes.forEach((_, k) => {
    b[21 + k] = k;
  });
  lanes.forEach((l, k) => {
    b.set(l, 21 + lanes.length + k * points);
  });
  return b.buffer;
}

const view = { width: 1000, height: 300, seconds: 10, playhead: 0.25 };

test("waveform bytes parse, and garbage does not", () => {
  const w = parseWaveform(bytes(3, [[1, 2, 3]]));
  expect(w?.points).toBe(3);
  expect(w?.lanes[0]?.kind).toBe("low");
  expect(Array.from(w?.lanes[0]?.data ?? [])).toEqual([1, 2, 3]);
  expect(parseWaveform(new ArrayBuffer(8))).toBeNull();
});

test("pixels and output time map both ways, the playhead a quarter in", () => {
  expect(timeAtX(view, 100, 250)).toBe(100);
  expect(xAtTime(view, 100, 101)).toBe(350);
});

test("a stretched song is drawn stretched; nothing where it does not play", () => {
  // 10 s of audio: loud from 2 s to 3 s of the song.
  const data = Array.from({ length: 1000 }, (_, i) => (i >= 200 && i < 300 ? 255 : 0));
  const w = parseWaveform(bytes(1000, [data]));
  const at = (rate: number) => {
    const cols = columns({ waveform: w, detail: null, map: steady(0, 0, rate, 8) }, view, 0)[0];
    return [...(cols ?? [])].map((c, x) => (c > 0.5 ? x : -1)).filter((x) => x >= 0);
  };
  const plain = at(1);
  expect(plain[0]).toBe(450); // 2 s after the playhead at 100 px a second
  expect(plain.length).toBeGreaterThanOrEqual(99);
  const fast = at(2);
  expect(fast[0]).toBe(350); // played twice as fast: it arrives in 1 s, lasts half as long
  expect(fast.length).toBeLessThan(60);
  // After `until` the song is gone.
  const cut = columns({ waveform: w, detail: null, map: steady(0, 0, 1, 2.5) }, view, 0)[0];
  expect(cut?.[600]).toBe(0);
});

test("synced decks share their beat lines through their warps", () => {
  const beats = Array.from({ length: 40 }, (_, i) => i * 0.5);
  const detail = (offset: number) =>
    ({
      beats: beats.map((b) => b + offset),
      bars: beats.filter((_, i) => i % 4 === 0).map((b, i) => ({ bar: i + 1, time_s: b + offset })),
    }) as unknown as TrackDetailView;
  // A at its own speed; B's song time 30 s lands on output 0, at 0.5 s a beat too.
  const a = {
    waveform: null,
    detail: detail(0),
    map: warped([
      [0, 0],
      [20, 20],
    ]),
  };
  const b = {
    waveform: null,
    detail: detail(30),
    map: warped([
      [0, 30],
      [20, 50],
    ]),
  };
  const xa = gridLines(a, view, 2).map((l) => xAtTime(view, 2, l.u));
  const xb = gridLines(b, view, 2).map((l) => xAtTime(view, 2, l.u));
  expect(xb.length).toBeGreaterThan(10);
  for (const x of xb) expect(xa).toContain(x);
});

test("lanes evaluate linearly between breakpoints and hold outside", () => {
  const pts: Array<[number, number]> = [
    [10, 1],
    [20, 0],
  ];
  expect(laneAt(pts, 5, 9)).toBe(1);
  expect(laneAt(pts, 15, 9)).toBe(0.5);
  expect(laneAt(pts, 25, 9)).toBe(0);
  expect(laneAt(undefined, 25, 9)).toBe(9);
});

test("nothing is drawn before a song starts or after it ends", () => {
  const w = parseWaveform(bytes(100, [Array.from({ length: 100 }, () => 200)]));
  // The song starts 1 s after the playhead.
  const cols = columns({ waveform: w, detail: null, map: steady(1, 0) }, view, 0)[0] ?? [];
  expect(cols[300]).toBe(0);
  expect(cols[360]).toBeGreaterThan(0.5);
  // 100 points at 100 a second: it ends 2 s after the playhead.
  expect(cols[460]).toBe(0);
});
