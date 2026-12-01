// Display helpers shared by every screen.

import type { TrackView } from "../api/types.gen.ts";

/** Seconds as `h:mm:ss`, as the `dj` console prints them. Negative and unknown show as 0. */
export function clock(seconds: number | null | undefined): string {
  const s = Math.max(0, Math.round(seconds ?? 0));
  const h = Math.floor(s / 3600);
  const m = Math.floor(s / 60) % 60;
  return `${h}:${String(m).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/** Seconds as `m:ss` for positions inside a track. */
export function minutes(seconds: number | null | undefined): string {
  const s = Math.max(0, Math.floor(seconds ?? 0));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** How a track is named on screen: artist and title from its tags, else its file name. */
export function trackLabel(t: Pick<TrackView, "name" | "title" | "artist">): string {
  const title = t.title?.trim();
  const artist = t.artist?.trim();
  if (title && artist) return `${artist} – ${title}`;
  if (title) return title;
  return t.name;
}

/** Time until `at` (set seconds) from `now`: "now", "in 12 s", "in 1:05". */
export function countdown(at: number, now: number): string {
  const left = Math.ceil(at - now);
  if (left <= 0) return "now";
  if (left < 60) return `in ${left} s`;
  return `in ${minutes(left)}`;
}
