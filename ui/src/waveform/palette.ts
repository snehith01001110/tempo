// The renderer's colours, read from the design tokens (ADR 0030) once per mount.

import type { LaneKind } from "../api/types.gen.ts";
import type { Palette } from "./render.ts";

const FALLBACK: Palette = {
  lanes: {
    low: "#ff6a4d",
    mid: "#35d6a4",
    high: "#5aa9ff",
    bass: "#ff6a4d",
    other: "#35d6a4",
    drums: "#5aa9ff",
    vocals: "#ffd166",
  },
  beat: "rgba(238,242,247,0.22)",
  bar: "rgba(238,242,247,0.5)",
  text: "#eef2f7",
  played: "rgba(11,14,19,0.6)",
  playhead: "#eef2f7",
  marker: "#a3afbe",
};

/** Bands and stems share colour slots: low is bass, mid is other, high is drums. */
export const LANE_TOKEN: Record<LaneKind, string> = {
  low: "--lane-bass",
  bass: "--lane-bass",
  mid: "--lane-other",
  other: "--lane-other",
  high: "--lane-drums",
  drums: "--lane-drums",
  vocals: "--lane-vocals",
};

/** What a lane is called on screen. */
export const LANE_LABEL: Record<LaneKind, string> = {
  low: "LOW",
  mid: "MID",
  high: "HIGH",
  bass: "BASS",
  other: "OTHER",
  drums: "DRUMS",
  vocals: "VOCALS",
};

export function palette(el: Element | null): Palette {
  if (!el || typeof getComputedStyle !== "function") return FALLBACK;
  const css = getComputedStyle(el);
  const v = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  const lanes = { ...FALLBACK.lanes };
  for (const k of Object.keys(lanes) as LaneKind[]) {
    lanes[k] = v(LANE_TOKEN[k], FALLBACK.lanes[k]);
  }
  return {
    lanes,
    beat: v("--grid-beat", FALLBACK.beat),
    bar: v("--grid-bar", FALLBACK.bar),
    text: v("--color-text", FALLBACK.text),
    played: FALLBACK.played,
    playhead: v("--playhead", FALLBACK.playhead),
    marker: v("--color-text-muted", FALLBACK.marker),
  };
}
