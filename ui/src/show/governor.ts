// The governor (ADR 0031, `docs/m10/4-show.md` section 3): the audio always wins. If 30 frames
// in a row are slow, or the engine reports an underrun, the show steps its quality down one
// level; after 20 s with neither it steps back up one level. Pure state, no timers: the frame
// loop feeds it frame intervals and underruns, with the time.

export type RendererKind = "webgl" | "canvas";

export interface Quality {
  name: string;
  renderer: RendererKind;
  /** Bloom buffer size as a fraction of the canvas; 0 for no bloom. */
  bloom: number;
  /** Most device pixels per CSS pixel. */
  pixelRatio: number;
  fps: number;
}

/** From best to cheapest. */
export const LEVELS: readonly Quality[] = [
  { name: "full", renderer: "webgl", bloom: 0.5, pixelRatio: 2, fps: 60 },
  { name: "bloom-quarter", renderer: "webgl", bloom: 0.25, pixelRatio: 2, fps: 60 },
  { name: "ratio-1.5", renderer: "webgl", bloom: 0.25, pixelRatio: 1.5, fps: 60 },
  { name: "ratio-1", renderer: "webgl", bloom: 0, pixelRatio: 1, fps: 60 },
  { name: "30-fps", renderer: "webgl", bloom: 0, pixelRatio: 1, fps: 30 },
  { name: "canvas", renderer: "canvas", bloom: 0, pixelRatio: 1, fps: 30 },
];

/** A frame slower than this is slow, ms (or the level's own frame time plus a little). */
export const SLOW_FRAME_MS = 20;
/** This many slow frames in a row step down. */
export const SLOW_RUN = 30;
/** An underrun this recent steps down, ms. */
export const UNDERRUN_WINDOW_MS = 10_000;
/** This long clean steps back up, ms. */
export const CLEAN_MS = 20_000;

export class Governor {
  private lvl: number;
  private floor: number;
  private slow = 0;
  /** When the last trouble (a step down, or a step up) happened. */
  private since: number;
  private underrunAt: number | null = null;
  private handledUnderrun: number | null = null;

  constructor(nowMs: number, start = 0) {
    this.lvl = start;
    this.floor = 0;
    this.since = nowMs;
  }

  get level(): number {
    return this.lvl;
  }

  get quality(): Quality {
    return LEVELS[this.lvl] ?? (LEVELS[LEVELS.length - 1] as Quality);
  }

  /** The slowest a frame may be at this level before it counts as slow, ms. */
  private limit(): number {
    return Math.max(SLOW_FRAME_MS, 1000 / this.quality.fps + 4);
  }

  /** A frame was shown `intervalMs` after the previous one. Returns true if the level changed. */
  frame(intervalMs: number, nowMs: number): boolean {
    this.slow = intervalMs > this.limit() ? this.slow + 1 : 0;
    if (this.slow >= SLOW_RUN) return this.down(nowMs);
    if (
      this.underrunAt !== null &&
      this.handledUnderrun !== this.underrunAt &&
      nowMs - this.underrunAt <= UNDERRUN_WINDOW_MS
    ) {
      this.handledUnderrun = this.underrunAt;
      return this.down(nowMs);
    }
    const recentUnderrun = this.underrunAt !== null && nowMs - this.underrunAt < CLEAN_MS;
    if (this.lvl > this.floor && nowMs - this.since >= CLEAN_MS && !recentUnderrun) {
      this.lvl -= 1;
      this.since = nowMs;
      return true;
    }
    return false;
  }

  /** The engine reported an underrun (its counter went up) at `nowMs`. */
  underrun(nowMs: number) {
    this.underrunAt = nowMs;
  }

  /** WebGL is gone (no context, or it was lost): Canvas 2D from now on. */
  noWebgl(nowMs: number) {
    this.floor = LEVELS.length - 1;
    this.lvl = this.floor;
    this.since = nowMs;
  }

  /** Puts the governor at `level` (tests and the frame-budget check). */
  force(level: number, nowMs: number) {
    this.lvl = Math.max(this.floor, Math.min(LEVELS.length - 1, level));
    this.since = nowMs;
    this.slow = 0;
  }

  private down(nowMs: number): boolean {
    this.slow = 0;
    this.since = nowMs;
    if (this.lvl >= LEVELS.length - 1) return false;
    this.lvl += 1;
    return true;
  }
}
