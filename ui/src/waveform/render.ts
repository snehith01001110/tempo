// The waveform renderer (HU-11): draws one or two decks for output time `t` onto a canvas.
// No React here; scenes own it and call `drawDecks` from their frame loop.
//
// Mapping: a pixel column x stands for output time `t + (x − playheadX) / pps`; a song's time
// there comes from its time map, so a stretched song is drawn stretched and two synced songs
// share their beat lines by construction.

import type { LaneKind, TrackDetailView } from "../api/types.gen.ts";
import { peakOver, secondsPerPoint, type TimeMap, type Waveform } from "./data.ts";

export interface DeckInput {
  waveform: Waveform | null;
  detail: TrackDetailView | null;
  map: TimeMap;
  /** What the mixer lets through of a lane at output time t, 0..1 (1 without a mixer). */
  gain?: (t: number, lane: LaneKind) => number;
}

export interface View {
  /** CSS pixels. */
  width: number;
  height: number;
  /** Seconds across the width. */
  seconds: number;
  /** Playhead position, 0..1 of the width. */
  playhead: number;
}

export interface Palette {
  lanes: Record<LaneKind, string>;
  beat: string;
  bar: string;
  text: string;
  played: string;
  playhead: string;
  marker: string;
}

/** Pixels per second. */
export const pps = (v: View) => v.width / v.seconds;

/** Output time at pixel column x. */
export const timeAtX = (v: View, t: number, x: number) => t + (x - v.playhead * v.width) / pps(v);

/** Pixel column of output time u. */
export const xAtTime = (v: View, t: number, u: number) =>
  Math.round(v.playhead * v.width + (u - t) * pps(v));

/** The lane heights, 0..1, per column for one deck (for tests and for drawing). */
export function columns(deck: DeckInput, v: View, t: number): Float32Array[] {
  const w = deck.waveform;
  const n = Math.ceil(v.width);
  if (!w) return [];
  const spp = secondsPerPoint(w);
  const step = 1 / pps(v);
  const end = w.points * spp;
  return w.lanes.map((lane) => {
    const out = new Float32Array(n);
    for (let x = 0; x < n; x++) {
      const u = timeAtX(v, t, x);
      const a = deck.map.song(u);
      const b = deck.map.song(u + step);
      // Nothing before the song starts or after it ends.
      if (a === null || b === null || Math.max(a, b) < 0 || Math.min(a, b) > end) continue;
      const peak = peakOver(lane.data, Math.min(a, b) / spp, Math.max(a, b) / spp) / 255;
      out[x] = peak * (deck.gain ? Math.max(0, Math.min(1, deck.gain(u, lane.kind))) : 1);
    }
    return out;
  });
}

/** Beat lines visible: output time, whether a bar line, the bar number. */
export function gridLines(
  deck: DeckInput,
  v: View,
  t: number,
): { u: number; bar: number | null }[] {
  const d = deck.detail;
  if (!d) return [];
  const from = timeAtX(v, t, 0);
  const to = timeAtX(v, t, v.width);
  const bars = new Map(d.bars.map((b) => [Math.round(b.time_s * 1000), b.bar]));
  const out: { u: number; bar: number | null }[] = [];
  for (const s of d.beats) {
    const u = deck.map.output(s);
    if (u === null || u < from || u > to) continue;
    out.push({ u, bar: bars.get(Math.round(s * 1000)) ?? null });
  }
  return out;
}

/**
 * Draws `decks` stacked top to bottom into `ctx` (already scaled to CSS pixels). Each deck
 * gets an equal band; inside it, its lanes are stacked rows of mirrored bars.
 */
export function drawDecks(
  ctx: CanvasRenderingContext2D,
  decks: DeckInput[],
  v: View,
  t: number,
  palette: Palette,
) {
  ctx.clearRect(0, 0, v.width, v.height);
  const band = v.height / Math.max(1, decks.length);
  const px = Math.round(v.playhead * v.width);
  decks.forEach((deck, k) => {
    const top = Math.round(k * band);
    const cols = columns(deck, v, t);
    const rows = Math.max(1, cols.length);
    const rowH = band / rows;
    cols.forEach((col, r) => {
      const lane = deck.waveform?.lanes[r]?.kind ?? "mid";
      const mid = top + rowH * r + rowH / 2;
      const half = rowH / 2 - 1;
      // Upcoming audio full colour; what has passed the playhead dimmed.
      for (const [from, to, alpha] of [
        [px, col.length, 1],
        [0, px, 0.35],
      ] as const) {
        ctx.globalAlpha = alpha;
        ctx.fillStyle = palette.lanes[lane];
        ctx.beginPath();
        for (let x = from; x < to; x++) {
          const h = Math.round((col[x] ?? 0) * half);
          if (h > 0) ctx.rect(x, Math.round(mid - h), 1, 2 * h);
        }
        ctx.fill();
      }
      ctx.globalAlpha = 1;
    });
    // The grid: beat ticks and numbered bar lines across the deck's band.
    const lines = gridLines(deck, v, t);
    ctx.fillStyle = palette.beat;
    for (const l of lines) {
      const x = xAtTime(v, t, l.u);
      if (l.bar === null) ctx.fillRect(x, top + band - 6, 1, 6);
    }
    ctx.fillStyle = palette.bar;
    const label = Math.max(14, Math.min(22, Math.round(band / 16)));
    ctx.font = `${label}px ui-monospace, Menlo, monospace`;
    for (const l of lines) {
      if (l.bar === null) continue;
      const x = xAtTime(v, t, l.u);
      ctx.fillRect(x, top, 1, band);
      ctx.fillText(String(l.bar), x + 4, top + label + 2);
    }
  });
  ctx.fillStyle = palette.playhead;
  ctx.fillRect(px - 1, 0, 2, v.height);
}
