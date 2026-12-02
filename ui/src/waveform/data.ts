// Waveform bytes (ADR 0028) and the time maps that place a song on the output timeline.
//
// Everything here is pure: the renderer draws from these, and tests check them directly.

import type { LaneKind } from "../api/types.gen.ts";

export interface Waveform {
  sampleRate: number;
  framesPerPoint: number;
  points: number;
  lanes: { kind: LaneKind; data: Uint8Array }[];
}

const KINDS: LaneKind[] = ["low", "mid", "high", "drums", "bass", "vocals", "other"];

/** Reads the `DJWF` layout of `GET /v1/tracks/{id}/waveform`; null if it is not one. */
export function parseWaveform(buf: ArrayBuffer): Waveform | null {
  const b = new Uint8Array(buf);
  if (b.length < 21 || String.fromCharCode(b[0] ?? 0, b[1] ?? 0, b[2] ?? 0, b[3] ?? 0) !== "DJWF")
    return null;
  const v = new DataView(buf);
  if (v.getUint32(4, true) !== 1) return null;
  const sampleRate = v.getUint32(8, true);
  const framesPerPoint = v.getUint32(12, true);
  const points = v.getUint32(16, true);
  const n = b[20] ?? 0;
  let at = 21 + n;
  if (b.length < at + n * points) return null;
  const lanes = [];
  for (let k = 0; k < n; k++) {
    const kind = KINDS[b[21 + k] ?? 255];
    if (!kind) return null;
    lanes.push({ kind, data: b.subarray(at, at + points) });
    at += points;
  }
  return { sampleRate, framesPerPoint, points, lanes };
}

/** Seconds of song per point. */
export const secondsPerPoint = (w: Waveform) => w.framesPerPoint / w.sampleRate;

/** The largest value of `data` over points `[from, to)`, 0 outside. */
export function peakOver(data: Uint8Array, from: number, to: number): number {
  const a = Math.max(0, Math.floor(from));
  const z = Math.min(data.length, Math.max(a + 1, Math.ceil(to)));
  let m = 0;
  for (let i = a; i < z; i++) m = Math.max(m, data[i] ?? 0);
  return m;
}

/** Output seconds ↔ song seconds for one song. */
export interface TimeMap {
  /** Song time at output time `t`, or null where the song does not play. */
  song(t: number): number | null;
  /** Output time of song time `s`, or null outside. */
  output(s: number): number | null;
}

/** A song playing at a steady `rate` that is at `position` at output time `at`. */
export function steady(
  at: number,
  position: number,
  rate = 1,
  until = Number.POSITIVE_INFINITY,
): TimeMap {
  const r = rate > 0 ? rate : 1;
  return {
    song: (t) => (t > until ? null : position + (t - at) * r),
    output: (s) => {
      const t = at + (s - position) / r;
      return t > until ? null : t;
    },
  };
}

/** A song through a warp map: `[output s, song s]` points, linear between them. */
export function warped(points: Array<[number, number]>): TimeMap {
  const lerp = (x: number, i: 0 | 1) => {
    for (let k = 0; k + 1 < points.length; k++) {
      const p = points[k];
      const q = points[k + 1];
      if (!p || !q) continue;
      const [px, py] = i === 0 ? p : [p[1], p[0]];
      const [qx, qy] = i === 0 ? q : [q[1], q[0]];
      if (x >= px && x <= qx) {
        const f = qx === px ? 0 : (x - px) / (qx - px);
        return py + f * (qy - py);
      }
    }
    return null;
  };
  return { song: (t) => lerp(t, 0), output: (s) => lerp(s, 1) };
}

/** A lane's breakpoints `[t, value]` evaluated at `t` (linear between, held outside). */
export function laneAt(
  points: Array<[number, number]> | undefined,
  t: number,
  fallback: number,
): number {
  if (!points || points.length === 0) return fallback;
  const first = points[0];
  const last = points[points.length - 1];
  if (!first || !last) return fallback;
  if (t <= first[0]) return first[1];
  if (t >= last[0]) return last[1];
  for (let k = 0; k + 1 < points.length; k++) {
    const p = points[k];
    const q = points[k + 1];
    if (p && q && t >= p[0] && t <= q[0]) {
      return q[0] === p[0] ? q[1] : p[1] + ((t - p[0]) / (q[0] - p[0])) * (q[1] - p[1]);
    }
  }
  return fallback;
}
