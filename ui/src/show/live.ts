// The show's input from what the engine says live (SH-04): the status, the transitions'
// details and the songs' visuals, at an output time. Pure, so the console, the room display
// and the tests build the scene the same way.

import type { PlayingView, TransitionDetailView } from "../api/types.gen.ts";
import type { Visuals } from "../display/model.ts";
import type { SceneInput } from "./scene.ts";

/** Seconds the horizon band averages the output level over (section 2.1). */
export const LEVEL_WINDOW_S = 3;

/** The output meter at one heard time. */
export interface LevelSample {
  /** Heard output time, s. */
  t: number;
  /** Momentary loudness, LUFS. */
  lufs: number;
}

export interface LiveFacts {
  /** The status's output time: where `playing.position_s` is. */
  nowS: number | null;
  playing: PlayingView | null;
  /** Details known of the transition running, the next one (or the pending skip's) and the
   * last one. */
  details: TransitionDetailView[];
  /** The transition the gate stands for. */
  next: { id: string; skipping: boolean } | null;
  /** The output meter, newest last. */
  levels: LevelSample[];
  reduceMotion: boolean;
}

/** The meter's newest reading at or before heard time `t` (the newest of all if none is). */
export function meterAt(levels: LevelSample[], t: number): number | null {
  for (let i = levels.length - 1; i >= 0; i--) {
    const l = levels[i];
    if (l && l.t <= t + 1e-6) return l.lufs;
  }
  return levels[levels.length - 1]?.lufs ?? null;
}

/** The output level over the `window` seconds up to `t`: the power mean of the readings, LUFS. */
export function levelOver(
  levels: LevelSample[],
  t: number,
  window = LEVEL_WINDOW_S,
): number | null {
  let sum = 0;
  let n = 0;
  for (const l of levels) {
    if (l.t > t + 1e-6 || l.t <= t - window || !Number.isFinite(l.lufs)) continue;
    sum += 10 ** (l.lufs / 10);
    n += 1;
  }
  return n === 0 ? meterAt(levels, t) : 10 * Math.log10(sum / n);
}

/**
 * The output times over which the playing song plays at its steady rate: from the start of the
 * transition that brought it in, to the start of the one that takes it out. Outside them a
 * transition's warp places it, or it does not play.
 */
export function steadyWindow(
  track: string,
  details: TransitionDetailView[],
): { from?: number; until?: number } {
  let from: number | undefined;
  let until: number | undefined;
  for (const d of details) {
    if (d.decks[1]?.track === track && (from === undefined || d.start_s > from)) from = d.start_s;
  }
  for (const d of details) {
    if (d.decks[0]?.track !== track) continue;
    if (from !== undefined && d.start_s < from) continue;
    if (until === undefined || d.start_s < until) until = d.start_s;
  }
  return {
    ...(from === undefined ? {} : { from }),
    ...(until === undefined ? {} : { until }),
  };
}

/** The scene's input at output time `t` from the live facts. Pure. */
export function liveInput(t: number, visuals: Visuals, f: LiveFacts): SceneInput {
  const p = f.playing;
  const steadyPlay =
    p && p.position_s !== null && p.rate !== null && f.nowS !== null
      ? {
          track: p.track.id,
          position: p.position_s,
          rate: p.rate,
          at: f.nowS,
          ...steadyWindow(p.track.id, f.details),
        }
      : null;
  return {
    t,
    visuals,
    playing: steadyPlay,
    transitions: f.details,
    next: f.next,
    meterLufs: meterAt(f.levels, t),
    levelLufs: levelOver(f.levels, t),
    reduceMotion: f.reduceMotion,
  };
}

/** Nothing to draw: the plain alone (the still states' scene). */
export function plainInput(reduceMotion = false): SceneInput {
  return {
    t: 0,
    visuals: { details: new Map(), waveforms: new Map() },
    playing: null,
    transitions: [],
    next: null,
    meterLufs: null,
    levelLufs: null,
    reduceMotion,
  };
}
