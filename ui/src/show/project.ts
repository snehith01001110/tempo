// World to screen for the show (`docs/m10/4-show.md` sections 2.1 and 3): a second pure
// function, from a scene description and a viewport to pixels. The renderers draw what this
// returns and nothing else; words (bar numbers, section names, the gate's caption) are placed
// from it as DOM elements.
//
// The camera: the now line crosses the screen at 24 % of the height from the bottom, the
// horizon is at 40 % from the top, the road is 46 % of the width at the now line, and full
// scale is 18 % of the height there. Things `z` seconds ahead shrink toward the horizon by
// DEPTH_S / (DEPTH_S + z).

import type { LaneKind } from "../api/types.gen.ts";
import { BEHIND_S, type Label, type Ridge, type Scene, ZONE_EDGES, type Zones } from "./scene.ts";

export const NOW_FROM_BOTTOM = 0.24;
export const HORIZON_FROM_TOP = 0.4;
export const ROAD_AT_NOW = 0.46;
export const FULL_SCALE = 0.18;
/** Seconds ahead at which things are drawn at half their size at the now line. */
export const DEPTH_S = 6;
/** The pulse region's largest size, CSS pixels (section 2.6). */
export const PULSE_MAX_W = 300;
export const PULSE_MAX_H = 120;
/** The plain: near black at the bottom, a little blue at the horizon (section 2.1). */
export const PLAIN_BOTTOM = "#05060a";
export const PLAIN_HORIZON = "#0b1020";

export type Rgb = [number, number, number];

/** Lane colours as 0..1 RGB (the `--lane-*` tokens, ADR 0030). */
export interface ShowPalette {
  lanes: Record<LaneKind, Rgb>;
}

export const hexRgb = (hex: string): Rgb => {
  const h = hex.trim().replace("#", "");
  const n = Number.parseInt(h.length === 3 ? [...h].map((c) => c + c).join("") : h, 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
};

export const DEFAULT_PALETTE: ShowPalette = {
  lanes: {
    low: hexRgb("#ff6a4d"),
    bass: hexRgb("#ff6a4d"),
    mid: hexRgb("#35d6a4"),
    other: hexRgb("#35d6a4"),
    high: hexRgb("#5aa9ff"),
    drums: hexRgb("#5aa9ff"),
    vocals: hexRgb("#ffd166"),
  },
};

export interface Viewport {
  /** CSS pixels. */
  width: number;
  height: number;
}

/** Fractions of the half-width where a ridge's profile is sampled, centre out. */
export const PROFILE: number[] = [
  0, 0.03, 0.06, 0.08, 0.1, 0.14, 0.18, 0.22, 0.26, 0.3, 0.34, 0.4, 0.46, 0.52, 0.6, 0.66, 0.72,
  0.78, 0.84, 0.9, 0.94, 0.97, 1,
];
/** Points per ridge: the profile mirrored about the centre. */
export const RIDGE_POINTS = PROFILE.length * 2 - 1;
/** Half-width of the soft blend between neighbouring zones, as a fraction of the half-width. */
const BLEND = 0.03;
/** Over the last part of the half-width the terrain falls to the ground. */
const EDGE_TAPER = 0.06;

export interface ProjectedRidge {
  /** Index of the ridge in `Scene.ridges`. */
  source: number;
  /** x, y per point, left to right, CSS pixels. */
  points: Float32Array;
  /** The ground under the ridge (the bottom of its fill), CSS pixels. */
  baseY: number;
  /** RGB per point, 0..1, before brightness. */
  colours: Float32Array;
  /** How much each point is raised, 0..1 (lines are drawn only where raised, unless fullWidth). */
  raised: Float32Array;
  brightness: number;
  fullWidth: boolean;
  /** The plain's colour at the ground, for the fill that hides farther ridges. */
  fill: Rgb;
  /** Line width, CSS pixels (thinner far away). */
  lineWidth: number;
  /** 0..1: how much a reverb washes the ridge (its send, SH-10); the renderers soften its edge. */
  wash: number;
  kind: Ridge["kind"];
  /** A sung line (SH-10): a thin line along the spine from the song's previous ridge to this
   * one (x0, y0, x1, y1), drawn before this ridge's fill so nearer terrain hides it; null
   * where the song does not sing here. */
  thread: { x0: number; y0: number; x1: number; y1: number; alpha: number; width: number } | null;
}

export interface ProjectedLabel {
  kind: Label["kind"];
  text: string;
  x: number;
  y: number;
  /** Font size, CSS pixels. */
  size: number;
  opacity: number;
  align: "right" | "left";
}

/** A word's box as drawn, roughly: its width from the text's length, its height from the size. */
function wordBox(l: ProjectedLabel) {
  const w = l.text.length * l.size * 0.62;
  const x0 = l.align === "left" ? l.x : l.x - w;
  return { x0, x1: x0 + w, y0: l.y - l.size * 1.2, y1: l.y };
}

/**
 * The words on the road with none over another (SH-11: a roll's repeat marks come a fraction
 * of a second apart and would pile up far ahead): nearest first, a farther word whose box
 * would touch one kept is left out. `z` is each word's distance ahead, s. Pure.
 */
export function apart(labels: ProjectedLabel[], z: number[]): ProjectedLabel[] {
  const order = labels.map((_, i) => i).sort((a, b) => (z[a] ?? 0) - (z[b] ?? 0));
  const kept: number[] = [];
  for (const i of order) {
    const l = labels[i];
    if (!l) continue;
    const b = wordBox(l);
    const touches = kept.some((j) => {
      const k = labels[j];
      if (!k) return false;
      const c = wordBox(k);
      return b.x0 < c.x1 && c.x0 < b.x1 && b.y0 < c.y1 && c.y0 < b.y1;
    });
    if (!touches) kept.push(i);
  }
  return kept.sort((a, b) => a - b).flatMap((i) => (labels[i] ? [labels[i]] : []));
}

export interface Frame {
  width: number;
  height: number;
  horizonY: number;
  nowY: number;
  /** The horizon band's light, 0..1. */
  horizon: number;
  ridges: ProjectedRidge[];
  /** The now line across the road; `light` 0..1 is a moment landing (section 2.4). */
  now: { x0: number; x1: number; y: number; light: number };
  gate: { x0: number; x1: number; y: number; height: number; skipping: boolean } | null;
  labels: ProjectedLabel[];
  /** The pulse: a soft light inside this box, at most PULSE_MAX_W × PULSE_MAX_H. */
  pulse: { x: number; y: number; w: number; h: number; intensity: number };
}

/** Size at `z` seconds ahead, relative to the now line. Behind the now line the size grows
 * along the tangent of the curve ahead (not the perspective), so played music passing under
 * the now line stays inside the window as it fades. */
export const depthScale = (z: number) => (z >= 0 ? DEPTH_S / (DEPTH_S + z) : 1 - z / DEPTH_S);
/** Behind the now line, the ground falls this far toward the bottom over BEHIND_S. */
const BEHIND_FALL = 0.9;

export const nowY = (v: Viewport) => v.height * (1 - NOW_FROM_BOTTOM);
export const horizonY = (v: Viewport) => v.height * HORIZON_FROM_TOP;
/** Screen y of the ground `z` seconds ahead. */
export const groundY = (v: Viewport, z: number) =>
  z >= 0
    ? horizonY(v) + (nowY(v) - horizonY(v)) * depthScale(z)
    : nowY(v) + (Math.min(-z, BEHIND_S) / BEHIND_S) * BEHIND_FALL * (v.height - nowY(v));
/** Road width at the now line, CSS pixels. */
export const roadPx = (v: Viewport) => v.width * ROAD_AT_NOW;
/** Screen x of a sideways position (road widths) `z` seconds ahead. */
export const screenX = (v: Viewport, z: number, x: number) =>
  v.width / 2 + x * roadPx(v) * depthScale(z);

const smooth = (e0: number, e1: number, x: number) => {
  const k = Math.max(0, Math.min(1, (x - e0) / (e1 - e0)));
  return k * k * (3 - 2 * k);
};

/** Weight of each zone at fraction `f` of the half-width (they sum to 1). */
export function zoneWeights(f: number): Zones {
  const w: Zones = [0, 0, 0, 0];
  let inside = 1;
  for (let k = 0; k < 4; k++) {
    const edge = ZONE_EDGES[k] ?? 1;
    // How far into the next zone we are past this zone's outer edge.
    const out = k === 3 ? 0 : smooth(edge - BLEND, edge + BLEND, f);
    w[k] = inside * (1 - out);
    inside *= out;
  }
  return w;
}

/** Height of a ridge's profile at fraction `f` of the half-width, 0..1. */
export function profileHeight(zones: Zones, f: number): number {
  const w = zoneWeights(f);
  const h = w[0] * zones[0] + w[1] * zones[1] + w[2] * zones[2] + w[3] * zones[3];
  return h * (1 - smooth(1 - EDGE_TAPER, 1, f));
}

const mix = (a: Rgb, b: Rgb, k: number): Rgb => [
  a[0] + (b[0] - a[0]) * k,
  a[1] + (b[1] - a[1]) * k,
  a[2] + (b[2] - a[2]) * k,
];

/** The plain's colour at screen y. */
export function plainAt(v: Viewport, y: number): Rgb {
  const k = Math.max(0, Math.min(1, (y - horizonY(v)) / (v.height - horizonY(v))));
  return mix(hexRgb(PLAIN_HORIZON), hexRgb(PLAIN_BOTTOM), k);
}

/** A sung line is not drawn across a gap longer than this between two ridges, s (a song
 * whose far field shows only bar lines still gets one; a jump in a warp does not). */
const THREAD_GAP_S = 2.5;
/** A sung line's width at the now line, CSS pixels, and its light against the ridge's. */
const THREAD_WIDTH = 2;
const THREAD_LIGHT = 0.9;

/** Projects a scene onto a viewport. Pure. */
export function project(scene: Scene, v: Viewport, palette: ShowPalette = DEFAULT_PALETTE): Frame {
  const full = FULL_SCALE * v.height;
  const ridges: ProjectedRidge[] = [];
  /** Each song's last ridge so far (far to near), for its sung line. */
  const spine = new Map<number, { x: number; y: number; z: number; sung: number }>();
  const centre = PROFILE.length - 1;
  scene.ridges.forEach((r, source) => {
    const deck = scene.decks[r.deck];
    if (!deck) return;
    const k = depthScale(r.z);
    const y0 = groundY(v, r.z);
    if (y0 > v.height + full) return;
    const points = new Float32Array(RIDGE_POINTS * 2);
    const colours = new Float32Array(RIDGE_POINTS * 3);
    const raised = new Float32Array(RIDGE_POINTS);
    const zoneRgb = deck.zones.map((z) => palette.lanes[z]) as [Rgb, Rgb, Rgb, Rgb];
    for (let i = 0; i < RIDGE_POINTS; i++) {
      const j = i - (PROFILE.length - 1);
      const f = PROFILE[Math.abs(j)] ?? 1;
      const x = r.offset + (Math.sign(j) * f) / 2;
      const h = profileHeight(r.zones, f);
      points[i * 2] = screenX(v, r.z, x);
      points[i * 2 + 1] = y0 - h * full * k;
      const w = zoneWeights(f);
      for (let c = 0 as 0 | 1 | 2; c < 3; c = (c + 1) as 0 | 1 | 2) {
        colours[i * 3 + c] =
          w[0] * zoneRgb[0][c] + w[1] * zoneRgb[1][c] + w[2] * zoneRgb[2][c] + w[3] * zoneRgb[3][c];
      }
      raised[i] = Math.min(1, h * 12);
    }
    let thread: ProjectedRidge["thread"] = null;
    if (r.echo === 0) {
      const top = { x: points[centre * 2] ?? 0, y: points[centre * 2 + 1] ?? 0 };
      const prev = spine.get(r.deck);
      if (prev && prev.sung > 0 && r.sung > 0 && prev.z - r.z <= THREAD_GAP_S) {
        // Behind the far end, the sung line is as faint as the fainter of its two ridges.
        thread = {
          x0: prev.x,
          y0: prev.y,
          x1: top.x,
          y1: top.y,
          alpha: THREAD_LIGHT * r.brightness * Math.min(prev.sung, r.sung),
          width: Math.max(1, THREAD_WIDTH * k),
        };
      }
      spine.set(r.deck, { ...top, z: r.z, sung: r.sung });
    }
    ridges.push({
      source,
      points,
      baseY: y0,
      colours,
      raised,
      brightness: r.brightness,
      fullWidth: r.fullWidth,
      fill: plainAt(v, y0),
      lineWidth: Math.max(1, (r.kind === "bar" ? 3 : r.kind === "beat" ? 2.4 : 1.8) * k),
      wash: r.wash,
      kind: r.kind,
      thread,
    });
  });
  const ny = nowY(v);
  const road = roadPx(v);
  const placed: ProjectedLabel[] = scene.labels.map((l) => {
    const k = depthScale(l.z);
    const edge = l.side === "left" ? l.offset - 0.5 : l.offset + 0.5;
    const pad = 10 * k;
    return {
      kind: l.kind,
      text: l.text,
      x: screenX(v, l.z, edge) + (l.side === "left" ? -pad : pad),
      y: groundY(v, l.z),
      size: Math.max(
        10,
        Math.min(l.kind === "section" ? 20 : 14, (l.kind === "section" ? 20 : 14) * k),
      ),
      opacity: l.opacity,
      align: l.side === "left" ? "right" : "left",
    };
  });
  const labels = apart(
    placed,
    scene.labels.map((l) => l.z),
  );
  const gate = scene.gate
    ? (() => {
        const g = scene.gate;
        const k = depthScale(g.z);
        return {
          x0: screenX(v, g.z, -0.55),
          x1: screenX(v, g.z, 0.55),
          y: groundY(v, g.z),
          height: full * 1.15 * k,
          skipping: g.skipping,
        };
      })()
    : null;
  const pw = Math.min(PULSE_MAX_W, road);
  const ph = Math.min(PULSE_MAX_H, full * 0.9);
  // The light follows the meter over half its range; the kick adds at most 35 % (50 % on a
  // bar's first beat) of the whole range on top.
  const intensity = Math.max(0, Math.min(1, 0.5 * scene.pulse.level + scene.pulse.kick));
  return {
    width: v.width,
    height: v.height,
    horizonY: horizonY(v),
    nowY: ny,
    horizon: scene.horizon,
    ridges,
    // No song, no now line: the still states are the plain alone (section 2.8).
    now:
      scene.decks.length === 0
        ? { x0: v.width / 2, x1: v.width / 2, y: ny, light: 0 }
        : { x0: v.width / 2 - road / 2, x1: v.width / 2 + road / 2, y: ny, light: scene.landing },
    gate,
    labels,
    pulse: {
      x: screenX(v, 0, scene.pulse.offset) - pw / 2,
      y: ny - ph * 0.75,
      w: pw,
      h: ph,
      intensity,
    },
  };
}
