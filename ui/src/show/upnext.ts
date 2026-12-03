// What the console's Now screen shows beside the landscape at the owner's request (ADR 0031,
// owner requests): the next song in a card that stays, and the transition's mixer moves while
// it plays. Pure functions of data and an output time, so frozen frames can hold them.

import type { TemplateKind, TrackView, TransitionDetailView } from "../api/types.gen.ts";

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

/** Seconds until the next mix at `t`, whole and rounded up; null once it has begun. */
export function untilMix(n: UpNext, t: number): number | null {
  const left = n.start_s - t;
  return left > 0 ? Math.ceil(left) : null;
}
