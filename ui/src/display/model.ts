// What the display draws from: track details and waveforms by id, and how a song sits on the
// output timeline alone or inside a transition.

import type {
  DeckView,
  LaneKind,
  TrackDetailView,
  TransitionDetailView,
} from "../api/types.gen.ts";
import { laneAt, steady, type TimeMap, type Waveform, warped } from "../waveform/data.ts";
import type { DeckInput } from "../waveform/render.ts";

export interface Visuals {
  details: Map<string, TrackDetailView>;
  waveforms: Map<string, Waveform>;
}

export const emptyVisuals = (): Visuals => ({ details: new Map(), waveforms: new Map() });

/** A song playing alone: at `position` at output time `at`, `rate` song seconds a second. */
export function soloDeck(
  v: Visuals,
  id: string,
  at: number,
  position: number,
  rate: number,
): DeckInput {
  return {
    waveform: v.waveforms.get(id) ?? null,
    detail: v.details.get(id) ?? null,
    map: steady(at, position, rate),
  };
}

/** Which EQ lane controls which waveform lane (stems follow their own gain lanes). */
const EQ_OF: Partial<Record<LaneKind, string>> = { low: "eq_low", mid: "eq_mid", high: "eq_high" };
const STEM_OF: Partial<Record<LaneKind, string>> = {
  drums: "stem_drums",
  bass: "stem_bass",
  vocals: "stem_vocals",
  other: "stem_other",
};

/** What the mixer lets through of `lane` at output time t: the fader times that band's gain. */
export function mixerGain(deck: DeckView, t: number, lane: LaneKind): number {
  const find = (p: string) => deck.lanes.find((l) => l.param === p)?.points;
  const fader = laneAt(find("gain"), t, 1);
  const band = EQ_OF[lane] ?? STEM_OF[lane];
  const g = band ? laneAt(find(band), t, 1) : 1;
  return Math.max(0, Math.min(1, fader * g));
}

/** The two decks of a transition, each through its warp and its mixer. */
export function transitionDecks(v: Visuals, d: TransitionDetailView): DeckInput[] {
  return d.decks.map((deck) => ({
    waveform: v.waveforms.get(deck.track) ?? null,
    detail: v.details.get(deck.track) ?? null,
    map: warped(deck.warp),
    gain: (t: number, lane: LaneKind) => mixerGain(deck, t, lane),
  }));
}

/**
 * The incoming song sliding onto the beat grid (the reveal's Align step): at `k` = 0 it plays
 * at its own tempo with its entry placed at the pivot; at `k` = 1 it is exactly the timeline's
 * warp. Between, its song time is interpolated, nothing else.
 */
export function aligning(v: Visuals, d: TransitionDetailView, k: number): DeckInput | null {
  const deck = d.decks[1];
  if (!deck) return null;
  const native = steady(d.pivot_s, d.spec.incoming_s, 1);
  const target = warped(deck.warp);
  const e = 1 - (1 - Math.max(0, Math.min(1, k))) ** 3;
  const map: TimeMap = {
    song: (t) => {
      const a = native.song(t);
      const b = target.song(t);
      if (a === null) return b;
      if (b === null) return e < 1 ? a : null;
      return a + (b - a) * e;
    },
    output: (s) => {
      const a = native.output(s);
      const b = target.output(s);
      if (a === null) return b;
      if (b === null) return e < 1 ? a : null;
      return a + (b - a) * e;
    },
  };
  return {
    waveform: v.waveforms.get(deck.track) ?? null,
    detail: v.details.get(deck.track) ?? null,
    map,
  };
}

/** The bar of song time `s`. */
export function barAt(d: TrackDetailView | null | undefined, s: number): number | null {
  if (!d) return null;
  let bar: number | null = null;
  for (const b of d.bars) {
    if (b.time_s <= s + 1e-6) bar = b.bar;
    else break;
  }
  return bar;
}

/** The section role at song time `s`. */
export function sectionAt(d: TrackDetailView | null | undefined, s: number): string | null {
  return d?.sections.find((x) => s >= x.start_s && s < x.end_s)?.role ?? null;
}
