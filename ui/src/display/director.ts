// The director (HU-12): which scene the display shows, and when. A pure function of what the
// status says, the next transition, and the heard time. All timing constants are here.

import type { RevealStep } from "./Reveal.tsx";

/** The reveal starts this long before a transition. */
export const REVEAL_LEAD_S = 40;
/** Each step's full length, seconds; Hold takes what is left. */
export const STEP_S: Record<Exclude<RevealStep, "hold">, number> = {
  candidates: 8,
  lock: 4,
  align: 10,
  plan: 8,
};
/** No step shorter than this, seconds. */
export const MIN_STEP_S = 1.5;
/** Below this, only Align and Plan show, together (as Plan). */
export const SHORT_S = 8;
/** Settle lasts this long after a transition ends. */
export const SETTLE_S = 10;
/** The display says the connection is lost after this much silence, ms. */
export const LOST_MS = 3000;

export type Scene = "idle" | "analysing" | "stopped" | "solo" | "reveal" | "mix" | "settle";

export interface DirectorInput {
  library: "empty" | "analysing" | "ready" | "failed" | "stopped";
  playing: boolean;
  /** Heard output time. */
  t: number;
  running: { start_s: number; end_s: number } | null;
  last: { end_s: number } | null;
  next: { start_s: number } | null;
  /** The DJ compared songs for the next one (a shortlist exists). */
  hasCandidates: boolean;
  /** Heard time at which the next transition's current recipe was first seen (a change during
   * the reveal restarts it from Lock). */
  recipeSince: number | null;
  /** Milliseconds since the last status. */
  silenceMs: number | null;
}

export interface Direction {
  scene: Scene;
  step: RevealStep | null;
  /** 0..1 through the step. */
  progress: number;
  /** Seconds to the next transition's start. */
  startsIn: number | null;
  lost: boolean;
}

/** The reveal's steps for `available` seconds. */
export function schedule(
  available: number,
  candidates: boolean,
  fromLock: boolean,
): { step: RevealStep; s: number }[] {
  if (available < SHORT_S) return [{ step: "plan", s: Math.max(available, 0) }];
  const order: Exclude<RevealStep, "hold">[] = [
    ...(candidates && !fromLock ? (["candidates"] as const) : []),
    ...(candidates ? (["lock"] as const) : []),
    "align",
    "plan",
  ];
  const full = order.reduce((a, k) => a + STEP_S[k], 0);
  const k = Math.min(1, available / full);
  const steps = order.map((step) => ({ step, s: Math.max(MIN_STEP_S, STEP_S[step] * k) }));
  const used = steps.reduce((a, x) => a + x.s, 0);
  return available > used ? [...steps, { step: "hold" as const, s: available - used }] : steps;
}

export function direct(i: DirectorInput): Direction {
  const lost = i.silenceMs !== null && i.silenceMs > LOST_MS;
  const base = { step: null, progress: 0, startsIn: null, lost };
  if (!i.playing) {
    if (i.library === "analysing") return { ...base, scene: "analysing" };
    if (i.library === "stopped") return { ...base, scene: "stopped" };
    return { ...base, scene: "idle" };
  }
  if (i.running && i.t >= i.running.start_s && i.t < i.running.end_s) {
    const p = (i.t - i.running.start_s) / Math.max(1e-3, i.running.end_s - i.running.start_s);
    return { ...base, scene: "mix", progress: p };
  }
  const startsIn = i.next ? i.next.start_s - i.t : null;
  if (i.next && startsIn !== null && startsIn <= REVEAL_LEAD_S && startsIn > 0) {
    const revealStart = i.next.start_s - REVEAL_LEAD_S;
    const since = i.recipeSince ?? revealStart;
    const fromLock = since > revealStart + 0.05;
    const begin = Math.max(revealStart, since);
    const steps = schedule(i.next.start_s - begin, i.hasCandidates, fromLock);
    let at = begin;
    for (const x of steps) {
      if (i.t < at + x.s) {
        return {
          ...base,
          scene: "reveal",
          step: x.step,
          progress: Math.max(0, Math.min(1, (i.t - at) / Math.max(1e-3, x.s))),
          startsIn,
        };
      }
      at += x.s;
    }
    return { ...base, scene: "reveal", step: "hold", progress: 1, startsIn };
  }
  if (i.last && i.t >= i.last.end_s && i.t < i.last.end_s + SETTLE_S) {
    return { ...base, scene: "settle", progress: (i.t - i.last.end_s) / SETTLE_S, startsIn };
  }
  return { ...base, scene: "solo", startsIn };
}
