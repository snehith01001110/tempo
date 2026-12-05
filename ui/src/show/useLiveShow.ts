// The show's live input (SH-04): the heard clock, the status, the songs' visuals and the
// transitions' details, gathered for `Stage`. The scene's input is read fresh from the status
// store on every frame (no re-render ten times a second); `liveInput` does the rest, purely.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useStatus, useStore } from "../api/hooks.tsx";
import type { TransitionDetailView, TransitionView } from "../api/types.gen.ts";
import { countdown } from "../design/format.ts";
import { currentKeyNotation } from "../design/keys.ts";
import { HeardClock } from "../host/clock.ts";
import { useTransitionDetail, useVisuals } from "../host/visuals.tsx";
import type { HudFacts } from "./hud.ts";
import { LEVEL_WINDOW_S, type LevelSample, liveInput } from "./live.ts";
import { fromView, type Moments, moments } from "./moments.ts";
import type { SceneInput } from "./scene.ts";
import type { UpNext } from "./upnext.ts";

const same = (a: TransitionView | null, b: TransitionView | null) =>
  a?.id === b?.id && a?.recipe === b?.recipe && a?.start_s === b?.start_s && a?.end_s === b?.end_s;

/** macOS Reduce Motion, followed as it changes. */
export function useReducedMotion(): boolean {
  const query = "(prefers-reduced-motion: reduce)";
  const [reduce, setReduce] = useState(
    () => typeof matchMedia === "function" && matchMedia(query).matches,
  );
  useEffect(() => {
    if (typeof matchMedia !== "function") return;
    const m = matchMedia(query);
    const on = () => setReduce(m.matches);
    m.addEventListener?.("change", on);
    return () => m.removeEventListener?.("change", on);
  }, []);
  return reduce;
}

/** The heard output time, steady, read every frame; `syncOffsetMs` is the display's sync. */
export function useHeardClock(syncOffsetMs = 0): () => number {
  const store = useStore();
  const clock = useRef(new HeardClock());
  const seen = useRef<unknown>(null);
  const last = useRef(0);
  const take = useCallback(() => {
    const st = store.getSnapshot();
    if (st.status && st.status !== seen.current && st.receivedAt !== null) {
      seen.current = st.status;
      clock.current.push(st.status, st.receivedAt);
    }
  }, [store]);
  useEffect(() => {
    take();
    return store.subscribe(take);
  }, [store, take]);
  return useCallback(() => {
    // Children read the clock before this hook's effect has run: take the status here too.
    take();
    const t = clock.current.time(performance.now());
    if (t !== null) last.current = t - syncOffsetMs / 1000;
    return last.current;
  }, [syncOffsetMs, take]);
}

export interface LiveShow {
  input: (t: number) => SceneInput;
  moments: (t: number) => Moments;
  mixingTail: (t: number) => string;
  reduceMotion: boolean;
  clock: () => number;
  next: HudFacts["next"];
  fallback: () => HudFacts["fallback"];
  xruns: () => number | null;
  /** The transitions the show knows: running, next, last. */
  running: TransitionView | null;
  upcoming: TransitionView | null;
  last: TransitionView | null;
  details: { running: TransitionDetailView | null; next: TransitionDetailView | null };
  /** The next song for the console's card (owner request). */
  upNext: (t: number) => UpNext | null;
  /** The transitions the console's mix panel can show (owner request). */
  mixList: (t: number) => (TransitionDetailView | null)[];
}

export function useLiveShow(syncOffsetMs = 0): LiveShow {
  const store = useStore();
  const clock = useHeardClock(syncOffsetMs);
  const reduceMotion = useReducedMotion();
  const playing = useStatus(
    (st) => st.status?.playing?.track ?? null,
    (a, b) => a?.id === b?.id && a?.title === b?.title && a?.artist === b?.artist,
  );
  const running = useStatus((st) => st.status?.transition ?? null, same);
  const last = useStatus((st) => st.status?.last_transition ?? null, same);
  const skipping = useStatus((st) => st.status?.pending_skip != null);
  const next = useStatus(
    (st) => st.status?.pending_skip?.transition ?? st.status?.upcoming[0] ?? null,
    same,
  );
  const runningDetail = useTransitionDetail(running?.id ?? null, running?.recipe ?? null);
  const nextDetail = useTransitionDetail(next?.id ?? null, next?.recipe ?? null);
  // The last one until it is measured: the result chip says how it went.
  const lastDetail = useTransitionDetail(last?.id ?? null, last?.recipe ?? null, true);
  const ids = useMemo(
    () =>
      [
        playing?.id,
        running?.from.id,
        running?.to.id,
        next?.from.id,
        next?.to.id,
        last?.from.id,
        last?.to.id,
        // The candidates' tiles.
        ...(nextDetail?.shortlist.map((c) => c.track) ?? []),
      ].filter((x): x is string => Boolean(x)),
    [playing, running, next, last, nextDetail],
  );
  const visuals = useVisuals(ids);

  // The output meter, as heard, over the last few seconds.
  const levels = useRef<LevelSample[]>([]);
  useEffect(() => {
    let seen: unknown = null;
    const take = () => {
      const st = store.getSnapshot().status;
      if (!st || st === seen) return;
      seen = st;
      const l = levels.current;
      const prev = l[l.length - 1];
      if (prev && st.heard_s < prev.t) l.length = 0;
      l.push({ t: st.heard_s, lufs: st.metrics.output_lufs });
      while ((l[0]?.t ?? st.heard_s) < st.heard_s - LEVEL_WINDOW_S - 2) l.shift();
    };
    take();
    return store.subscribe(take);
  }, [store]);

  const facts = useRef({
    visuals,
    details: [] as TransitionDetailView[],
    reduceMotion,
    runningDetail: null as TransitionDetailView | null,
    nextDetail: null as TransitionDetailView | null,
    lastDetail: null as TransitionDetailView | null,
  });
  facts.current = {
    runningDetail,
    nextDetail,
    lastDetail,
    visuals,
    details: [runningDetail, nextDetail, lastDetail].filter(
      (d, i, all): d is TransitionDetailView => d !== null && all.indexOf(d) === i,
    ),
    reduceMotion,
  };
  const input = useCallback(
    (t: number) => {
      const st = store.getSnapshot().status;
      const f = facts.current;
      const n = st?.pending_skip?.transition ?? st?.upcoming[0] ?? null;
      return liveInput(t, f.visuals, {
        nowS: st?.now_s ?? null,
        playing: st?.playing ?? null,
        details: f.details,
        next: n ? { id: n.id, skipping: st?.pending_skip != null } : null,
        levels: levels.current,
        reduceMotion: f.reduceMotion,
      });
    },
    [store],
  );
  const nextFacts = useMemo(
    () =>
      next
        ? { start_s: next.start_s, skipping, title: next.to.title?.trim() || next.to.name }
        : null,
    [next, skipping],
  );
  // The playing song as the status has it, moved on to the heard time.
  const fallback = useCallback(() => {
    const st = store.getSnapshot().status;
    const p = st?.playing;
    if (!st || !p) return null;
    const position =
      p.position_s === null || p.rate === null
        ? null
        : Math.max(0, p.position_s + (clock() - st.now_s) * p.rate);
    return { track: p.track, position, duration: p.duration_s };
  }, [store, clock]);
  const xruns = useCallback(() => store.getSnapshot().status?.metrics.xruns ?? null, [store]);

  // The moments (SH-05): when the next transition's current recipe was first seen, and the
  // pure function at a heard time.
  const recipe = useRef<{ key: string; at: number } | null>(null);
  const momentsAt = useCallback(
    (t: number): Moments => {
      const st = store.getSnapshot().status;
      const f = facts.current;
      const n = st?.pending_skip?.transition ?? st?.upcoming[0] ?? null;
      const key = n ? `${n.id}:${n.recipe}` : "";
      // What was planned before this page looked is not a choice it saw being made: no tiles
      // for it (a page opened mid-set, a display opened late). Changes after that are.
      if (recipe.current === null) recipe.current = { key, at: Number.NEGATIVE_INFINITY };
      else if (recipe.current.key !== key) recipe.current = { key, at: t };
      return moments({
        t,
        next: fromView(n, f.nextDetail),
        skip: st?.pending_skip ? { sooner: st.pending_skip.sooner } : null,
        running: fromView(st?.transition ?? null, f.runningDetail),
        last: fromView(st?.last_transition ?? null, f.lastDetail),
        recipeSince: n ? recipe.current.at : null,
        details: f.visuals.details,
        // A key lift's keys as the console names keys (SH-10, TX-11).
        keyCodes: currentKeyNotation() === "letter" ? "letter" : "open_key",
      });
    },
    [store],
  );
  /** The next song for the console's card (owner request): the pending skip's, else planned. */
  const upNext = useCallback((): UpNext | null => {
    const st = store.getSnapshot().status;
    const n = st?.pending_skip?.transition ?? st?.upcoming[0] ?? null;
    if (!n) return null;
    return {
      track: n.to,
      art: facts.current.visuals.details.get(n.to.id)?.art ?? false,
      template: n.template,
      params:
        facts.current.nextDetail?.id === n.id && facts.current.nextDetail.template === n.template
          ? facts.current.nextDetail.spec.params
          : null,
      start_s: n.start_s,
      skipping: st?.pending_skip != null,
    };
  }, [store]);
  /** The transitions the mix panel can show: running, next, the one just ended. */
  const mixList = useCallback(() => {
    const f = facts.current;
    return [f.runningDetail, f.nextDetail, f.lastDetail];
  }, []);
  /** "house_124_am is out in 12 s", for the mixing caption. */
  const mixingTail = useCallback(
    (t: number) => {
      const r = store.getSnapshot().status?.transition;
      if (!r) return "";
      return `${r.from.name} is out ${countdown(r.outgoing_end_s, Math.min(t, r.outgoing_end_s))}`;
    },
    [store],
  );
  return {
    input,
    moments: momentsAt,
    mixingTail,
    reduceMotion,
    clock,
    next: nextFacts,
    fallback,
    xruns,
    running,
    upcoming: next,
    last,
    details: { running: runningDetail, next: nextDetail },
    upNext,
    mixList,
  };
}
