// Frame measurements for the display's budget (HU-21). Off unless a test (or a person) sets
// `window.__djPerf = {}` before the display loads; then every waveform draw and frame interval
// is kept per scene, for the test to read.

export interface PerfStore {
  draws?: Record<string, number[]>;
  frames?: Record<string, number[]>;
}

declare global {
  interface Window {
    __djPerf?: PerfStore;
  }
}

let scene = "unknown";

/** The scene now on screen, for the measurements that follow. */
export function setPerfScene(name: string) {
  scene = name;
}

function push(into: Record<string, number[]>, v: number) {
  const list = into[scene] ?? [];
  list.push(v);
  into[scene] = list;
}

export function recordDraw(ms: number) {
  const p = typeof window === "undefined" ? undefined : window.__djPerf;
  if (!p) return;
  if (!p.draws) p.draws = {};
  push(p.draws, ms);
}

export function recordFrame(intervalMs: number) {
  const p = typeof window === "undefined" ? undefined : window.__djPerf;
  if (!p) return;
  if (!p.frames) p.frames = {};
  push(p.frames, intervalMs);
}
