// The words over the show (SH-04, `docs/m10/4-show.md` section 2.2): the title block, the
// countdown and the song strip, as data. Pure: a function of the scene's glance, the songs'
// details and the time, so frozen frames and the live console show the same words.

import type { TrackDetailView, TrackView } from "../api/types.gen.ts";
import type { Visuals } from "../display/model.ts";
import type { Glance } from "./scene.ts";

export interface HudModel {
  /** The song holding most of the mix (the playing one when nothing is drawn yet). */
  track: TrackView | null;
  /** Whether its artwork can be asked for. */
  art: boolean;
  /** Tempo as played, BPM. */
  bpm: number | null;
  /** Musical key, as the analysis names it. */
  key: string | null;
  /** Its stems are ready, so the road shows its four kinds of sound (SH-10, ST-04). */
  stems: boolean;
  /** Song time left at the speed it plays, s. */
  leftS: number | null;
  /** The next mix: seconds and bars of this song until it starts, and whether it is a skip. */
  next: { inS: number | null; bars: number | null; skipping: boolean };
  /** The next song's title, for the mix's marker on the line along the bottom. */
  nextTitle: string | null;
  /** The song along the bottom (without its detail yet: from the status, no mix marker). */
  strip: {
    detail: TrackDetailView | null;
    position: number;
    duration: number;
    exit: number | null;
  } | null;
}

export interface HudFacts {
  /** Output time now, s. */
  t: number;
  /** The next transition's start (output s), and whether it is a pending skip. */
  next: { start_s: number; skipping: boolean; title?: string | null } | null;
  /** The playing song from the status, and where it is, shown until the scene knows more. */
  fallback: { track: TrackView; position: number | null; duration: number | null } | null;
}

/** Seconds before the next mix at which a screen reader hears the countdown (SH-11): twice,
 * not every second. */
export const SPEAK_AT_S = [30, 10] as const;

/**
 * The countdown as a screen reader hears it: the words of the last of `SPEAK_AT_S` the
 * countdown has reached (as shown, whole seconds rounded up), or "" before the first and once
 * the mix has begun. The words change only at those points, so a polite live region holding
 * them speaks twice per mix. Pure.
 */
export function spokenCountdown(next: HudModel["next"], nextTitle: string | null): string {
  if (next.inS === null || next.inS <= 0) return "";
  const shown = Math.ceil(next.inS);
  let step: number | null = null;
  for (const at of SPEAK_AT_S) if (shown <= at) step = at;
  if (step === null) return "";
  const into = nextTitle ? `, into ${nextTitle}` : "";
  return `${next.skipping ? "Skipping" : "Next mix"} in ${step} seconds${into}`;
}

/** Bars of a song whose first beat lies after song time `from` and no later than `to`. */
export function barsBetween(d: TrackDetailView, from: number, to: number): number {
  let n = 0;
  for (const b of d.bars) if (b.time_s > from + 1e-6 && b.time_s <= to + 1e-6) n += 1;
  return n;
}

/** The words over the show at `facts.t`. Pure. */
export function hudOf(g: Glance, visuals: Visuals, facts: HudFacts): HudModel {
  const lead = g.lead;
  const detail = lead ? (visuals.details.get(lead.track) ?? null) : null;
  const fb = facts.fallback;
  const fallbackDetail = fb ? (visuals.details.get(fb.track.id) ?? null) : null;
  const d = detail ?? fallbackDetail;
  const track: TrackView | null = d
    ? { id: d.track.id, name: d.track.name, title: d.track.title, artist: d.track.artist }
    : (fb?.track ?? null);
  const rate = lead?.rate ?? null;
  const bpm = d?.track.bpm != null && rate !== null && detail ? d.track.bpm * rate : null;
  const position = detail && lead ? lead.position : null;
  const duration = d?.track.duration_s ?? null;
  const leftS =
    position !== null && duration !== null && rate !== null && rate > 0
      ? Math.max(0, (duration - position) / rate)
      : fb && fb.position !== null && fb.duration !== null
        ? Math.max(0, fb.duration - fb.position)
        : null;
  // Once the mix has begun there is no "next mix" to count to until the status names one.
  const next = facts.next && facts.next.start_s > facts.t ? facts.next : null;
  const inS = next ? next.start_s - facts.t : null;
  // Bars until the mix: from the gate when it is in view, else from where this song leaves.
  let bars: number | null = g.gate && g.gate.barsUntil !== null ? g.gate.barsUntil : null;
  if (bars === null && detail && position !== null && g.strip?.exit != null && next) {
    bars = g.strip.exit >= position ? barsBetween(detail, position, g.strip.exit) : null;
  }
  return {
    track,
    art: d?.art ?? false,
    bpm: Number.isFinite(bpm) ? bpm : null,
    key: d?.track.key ?? null,
    stems: d?.stems ?? false,
    leftS,
    next: { inS, bars: next ? bars : null, skipping: next?.skipping ?? false },
    nextTitle: next?.title ?? null,
    strip:
      detail && g.strip && g.strip.track === detail.track.id
        ? {
            detail,
            position: g.strip.position,
            duration: g.strip.duration,
            exit: g.strip.exit,
          }
        : fb && fb.position !== null && fb.duration !== null
          ? { detail: null, position: fb.position, duration: fb.duration, exit: null }
          : null,
  };
}

/** The title shown large: the title tag, else the file's name. */
export const titleOf = (t: Pick<TrackView, "name" | "title">) => t.title?.trim() || t.name;
