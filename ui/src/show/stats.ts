// The show's own budget as it stands (SH-08): the last few hundred draw times and frame
// intervals of the live show, and the governor's level, for the Health sheet. Written by the
// frame loop into fixed rings (no allocation per frame), read about once a second.

/** Frames kept: ten seconds at 60 frames a second. */
export const STATS_FRAMES = 600;

/** A fixed ring of the last `STATS_FRAMES` values. */
class Ring {
  private readonly v = new Float64Array(STATS_FRAMES);
  private n = 0;
  private at = 0;
  push(x: number) {
    this.v[this.at] = x;
    this.at = (this.at + 1) % STATS_FRAMES;
    if (this.n < STATS_FRAMES) this.n += 1;
  }
  /** The `q` quantile (0 to 1) of what is kept, or null when nothing is. */
  quantile(q: number): number | null {
    if (this.n === 0) return null;
    const sorted = Array.from(this.v.subarray(0, this.n)).sort((a, b) => a - b);
    const i = Math.min(this.n - 1, Math.max(0, Math.ceil(q * this.n) - 1));
    return sorted[i] ?? null;
  }
  clear() {
    this.n = 0;
    this.at = 0;
  }
}

const draws = new Ring();
const frames = new Ring();
let level: string | null = null;
let renderer: string | null = null;

/** One frame drawn by the live show: its draw time and the interval since the last, ms. */
export function noteFrame(drawMs: number, intervalMs: number | null) {
  draws.push(drawMs);
  if (intervalMs !== null) frames.push(intervalMs);
}

/** The governor's level and renderer now. */
export function noteLevel(name: string, kind: string) {
  level = name;
  renderer = kind;
}

/** What the Health sheet shows: p95 of the kept draws and frame intervals, ms. */
export interface ShowStats {
  drawP95: number | null;
  frameP95: number | null;
  level: string | null;
  renderer: string | null;
}

export function showStats(): ShowStats {
  return {
    drawP95: draws.quantile(0.95),
    frameP95: frames.quantile(0.95),
    level,
    renderer,
  };
}

/** Forget everything (tests). */
export function resetShowStats() {
  draws.clear();
  frames.clear();
  level = null;
  renderer = null;
}
