// What the console's Now screen shows beside the landscape at the owner's request (ADR 0031,
// owner requests): the next song in a card that stays, and the transition's mixer moves while
// it plays. Pure functions of data and an output time, so frozen frames can hold them.

import type {
  TechniqueParams,
  TemplateKind,
  TrackView,
  TransitionDetailView,
} from "../api/types.gen.ts";
import { type Jump, jumpsOf } from "./scene.ts";

/** The mix panel shows this long before a transition starts, s. */
export const MIX_LEAD_S = 8;
/** And this long after it ends, s. */
export const MIX_TAIL_S = 4;
/** Fading in and out takes this long at each end of that window, s. */
export const MIX_FADE_S = 0.6;

/** The next song as the card shows it. */
export interface UpNext {
  track: TrackView;
  /** Whether its artwork can be asked for. */
  art: boolean;
  template: TemplateKind;
  /** The parameters the planner chose, once the transition's detail is known: the card
   * names the technique with them ("Vocal echo out"). */
  params?: TechniqueParams | null;
  /** Output time the mix into it starts, s. */
  start_s: number;
  /** It comes by a pending skip. */
  skipping: boolean;
}

/** The transition whose moves the mix panel shows at `t`, and how opaque the panel is. */
export function mixAt(
  t: number,
  transitions: (TransitionDetailView | null)[],
): { d: TransitionDetailView; opacity: number } | null {
  for (const d of transitions) {
    if (!d) continue;
    const from = d.start_s - MIX_LEAD_S;
    const to = d.end_s + MIX_TAIL_S;
    if (t < from || t > to) continue;
    const opacity = Math.min(1, (t - from) / MIX_FADE_S, (to - t) / MIX_FADE_S);
    return { d, opacity: Math.max(0, opacity) };
  }
  return null;
}

/** A loop inside a transition (EN-01): which song repeats, how long a pass is (beats of the
 * song, and output seconds), how many passes it plays, and the output times of its jumps. A
 * roll (TX-09) repeats ever shorter passes: `lastBeats` and `lastS` are its last pass's (the
 * one before the last jump, as long as the last pass; a loop's are its `beats` and `passS`). */
export interface LoopRun {
  deck: "A" | "B";
  beats: number;
  passS: number;
  lastBeats: number;
  lastS: number;
  passes: number;
  jumps: number[];
}

/** The loops of a transition's two songs, from their warps' jumps, in time order. */
export function loopsOf(d: TransitionDetailView): LoopRun[] {
  const out: LoopRun[] = [];
  d.decks.forEach((deck, k) => {
    const native = deck.native_bpm ?? 120;
    const beat = 60 / Math.max(40, native);
    const rate = (deck.played_bpm ?? native) / native;
    let run: LoopRun | null = null;
    const beats = (j: Jump) => Math.round(((j.from - j.to) / beat) * 4) / 4;
    const secs = (j: Jump) => (j.from - j.to) / Math.max(0.01, rate);
    for (const j of jumpsOf(deck.warp)) {
      if (!run || j.pass === 2) {
        run = {
          deck: k === 0 ? "A" : "B",
          beats: beats(j),
          passS: secs(j),
          lastBeats: beats(j),
          lastS: secs(j),
          passes: j.passes,
          jumps: [],
        };
        out.push(run);
      }
      run.jumps.push(j.u);
      run.lastBeats = beats(j);
      run.lastS = secs(j);
    }
  });
  return out.sort((x, y) => (x.jumps[0] ?? 0) - (y.jumps[0] ?? 0));
}

const beatWords = (b: number) =>
  b === 0.5 ? "half a beat" : b === 1 ? "1 beat" : `${b.toLocaleString("en")} beats`;

/** "A repeats 4 beats", or for a roll "A rolls 2 beats down to half a beat". */
const runWords = (r: LoopRun) =>
  r.lastBeats === r.beats
    ? `${r.deck} repeats ${beatWords(r.beats)}`
    : `${r.deck} rolls ${beatWords(r.beats)} down to ${beatWords(r.lastBeats)}`;

/** The mix panel's line for the loops at `t`: the one playing says which pass it is on;
 * otherwise every loop, briefly. Null when the transition has none. */
export function loopWords(d: TransitionDetailView, t: number): string | null {
  const runs = loopsOf(d);
  if (runs.length === 0) return null;
  for (const r of runs) {
    const first = r.jumps[0] ?? 0;
    const last = r.jumps[r.jumps.length - 1] ?? 0;
    if (t < first - r.passS || t >= last + r.lastS) continue;
    const pass = 1 + r.jumps.filter((u) => u <= t + 1e-9).length;
    return `${runWords(r)} · ${pass} of ${r.passes}`;
  }
  return runs.map((r) => `${runWords(r)} ×${r.passes}`).join(", ");
}

/** Seconds until the next mix at `t`, whole and rounded up; null once it has begun. */
export function untilMix(n: UpNext, t: number): number | null {
  const left = n.start_s - t;
  return left > 0 ? Math.ceil(left) : null;
}
