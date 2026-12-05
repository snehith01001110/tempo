// The show as data (ADR 0031, `docs/m10/4-show.md` sections 2 and 3): one pure function from
// what the engine serves and an output time to everything the show draws. No canvas, no
// clock, no randomness: the same input gives the same description, which is what frozen
// frames, the renderers and the tests stand on.
//
// World units: `z` is output seconds ahead of the now line (negative behind it); sideways
// positions are in road widths (the road is 1 wide, centred on 0); heights are 0..1 of full
// scale. `project.ts` turns these into screen pixels.

import type {
  ClipRole,
  DeckView,
  LaneKind,
  SectionKind,
  SectionRole,
  SectionView,
  Stem,
  TemplateKind,
  TrackDetailView,
  TransitionDetailView,
} from "../api/types.gen.ts";
import type { Visuals } from "../display/model.ts";
import { mixerGain } from "../display/model.ts";
import { techniqueName } from "../display/techniques.ts";
import {
  laneAt,
  peakOver,
  secondsPerPoint,
  steady,
  type TimeMap,
  type Waveform,
  warped,
} from "../waveform/data.ts";

/** Seconds of output time shown ahead of the now line. */
export const AHEAD_S = 28;
/** Seconds behind the now line over which played music fades out. */
export const BEHIND_S = 3;
/** Beyond this, only beat lines are drawn, s. */
export const BEATS_ONLY_S = 12;
/** Beyond this, only bar lines are drawn, s. */
export const BARS_ONLY_S = 20;
/** Over this much distance a level of detail fades out instead of popping, s. */
const LOD_FADE_S = 2;
/** A song without a beat grid is cut every 8 ms of music (section 2.1). */
const GRIDLESS_STEP_S = 0.008;
/** ...and, so the far field still has lines, treated as "beats" every 0.5 s, "bars" every 2 s. */
const GRIDLESS_BEAT_S = 0.5;
const GRIDLESS_BAR_S = 2;
/** Farthest a deck moves sideways, at no share of the mix, road widths. */
export const MAX_OFFSET = 1.2;
/** Bar numbers every this many bars; labels drawn this far ahead, s. */
const BAR_LABEL_EVERY = 4;
const LABEL_AHEAD_S = 12;
/** Words fade out over the last this many seconds before the now line and leave there (SH-04:
 * past it they would run under the controls at the bottom of the window). */
const LABEL_LEAVE_S = 0.5;
/** The beat pulse (section 2.6): kick sizes, decay, and the fastest pulse rate. */
export const PULSE_BEAT = 0.35;
export const PULSE_BAR = 0.5;
export const PULSE_DECAY_S = 0.18;
/** Above this tempo the pulse falls on beats 1 and 3 only (≤ 2.5 pulses a second). */
export const PULSE_MAX_BPM = 150;
/** Loudness shown as 0 and as 1 by the pulse light and the horizon band, LUFS. */
const LEVEL_FLOOR_LUFS = -40;
const LEVEL_TOP_LUFS = -6;

/** The four zones across the road, from the centre out: spine, inner, middle, shoulders. */
export type Zones = [number, number, number, number];
/** Outer edge of each zone, as a fraction of the road's half-width. */
export const ZONE_EDGES: Zones = [0.08, 0.3, 0.6, 1];
/** Which lane fills each zone: with stems, and without (the mixer's bands). */
export const STEM_ZONES: [LaneKind, LaneKind, LaneKind, LaneKind] = [
  "vocals",
  "drums",
  "other",
  "bass",
];
export const BAND_ZONES: [LaneKind, LaneKind, LaneKind, LaneKind] = ["high", "mid", "mid", "low"];

export type LineKind = "sixteenth" | "beat" | "bar";

/** One song on the road: a song as the set plays it, or a clip a transition added (EN-02). */
export interface SceneDeck {
  track: string;
  /** The lane drawn in each zone, centre out. */
  zones: [LaneKind, LaneKind, LaneKind, LaneKind];
  stems: boolean;
  /** A clip a transition added (`tease`, `acapella`, `loop`; SH-10): drawn as a road of its
   * own; null for a song as the set plays it. */
  role: ClipRole | null;
  /** The stems it plays; null: the whole song. */
  sources: Stem[] | null;
  /** It gives only its vocal (a mashup, section 2.3): its terrain is the golden spine alone,
   * laid over the song it sings over (that song's sideways offset, no share of its own). */
  voice: boolean;
}

/** A cross-section of one song's terrain: a line across the road at one point of its grid. */
export interface Ridge {
  /** Index into `Scene.decks`. */
  deck: number;
  /** Output time it sounds at, s. */
  u: number;
  /** Seconds ahead of the now line (negative: played). */
  z: number;
  /** Song time, s. */
  s: number;
  kind: LineKind;
  /** The bar's number on a bar line that has one. */
  bar: number | null;
  /** Height per zone, centre out, 0..1: the lane's peak over this sixteenth times the mixer. */
  zones: Zones;
  /** 0..1: brighter on beats and bars, fading with distance and behind the now line. */
  brightness: number;
  /** Sideways position of this song's road at `u`, road widths (outgoing left, incoming right). */
  offset: number;
  /** Bar lines span the road even where the terrain is flat. */
  fullWidth: boolean;
  /** 0 for the sound itself; k for its k-th echo repeat (section 2.3). */
  echo: number;
  /** Inside a sung line (SH-10, AN-03): what the mixer lets through of the vocals, 0..1; 0
   * outside a line, where the lines are unknown, and on echo repeats. The renderers draw a
   * thin line along the spine between consecutive sung ridges of a song. */
  sung: number;
  /** 0..1: the deck's reverb send here (EN-03): a reverb wash, drawn as the ridge losing its
   * edges (section 2.3). */
  wash: number;
}

/** Where the next transition starts: an arch across the road. */
export interface Gate {
  /** The transition's id. */
  id: string;
  u: number;
  z: number;
  template: TemplateKind;
  /** The technique in plain words. */
  label: string;
  /** Bars of the playing song until the gate. */
  barsUntil: number | null;
  /** Seconds until it, 0 once passed. */
  inS: number;
  /** A pending skip (ADR 0026): drawn in the warning colour, says "Skipping". */
  skipping: boolean;
}

/** Words that travel with the terrain. */
export interface Label {
  /** A bar number, a section's name, a loop's repeat mark (SH-10, EN-01), or what an added
   * clip is ("tease", "voice", "loop"; SH-10, EN-02). */
  kind: "bar" | "section" | "repeat" | "clip";
  text: string;
  deck: number;
  u: number;
  z: number;
  offset: number;
  /** Bar numbers at the road's left edge, section names and repeat marks at its right. */
  side: "left" | "right";
  opacity: number;
}

/** The light where the terrain meets the now line (section 2.6). */
export interface Pulse {
  /** The output meter, 0..1. */
  level: number;
  /** The beat's kick, 0..PULSE_BAR, decaying over PULSE_DECAY_S. 0 with Reduce Motion. */
  kick: number;
  /** Sideways position of the loudest deck, road widths. */
  offset: number;
}

/** The whole song along the bottom (section 2.2). */
export interface Strip {
  track: string;
  /** Song seconds now. */
  position: number;
  duration: number;
  /** Song time where the DJ will leave, if planned. */
  exit: number | null;
}

export interface Scene {
  t: number;
  decks: SceneDeck[];
  /** Far to near, so a renderer can paint them in order. */
  ridges: Ridge[];
  gate: Gate | null;
  labels: Label[];
  pulse: Pulse;
  /** The horizon band's light, 0..1, from the output level over 3 s. */
  horizon: number;
  /** A moment landing (a cut, a drop): the now line's light across the road for one beat,
   * 1 at the pivot falling to 0 (section 2.4). 0 with Reduce Motion. */
  landing: number;
  strip: Strip | null;
}

export interface SceneInput {
  /** Output time drawn at the now line, s (the heard time). */
  t: number;
  visuals: Visuals;
  /**
   * The song playing at its steady rate: at song second `position` at output time `at`, over
   * output times `from` to `until` (unbounded when left out; a transition's warp takes over
   * where one places the song).
   */
  playing: {
    track: string;
    position: number;
    rate: number;
    at: number;
    from?: number;
    until?: number;
  } | null;
  /** Details of the transition running and of those planned, as far as they are known. */
  transitions: TransitionDetailView[];
  /** The transition the gate stands for (the pending skip's, or the next one). */
  next: { id: string; skipping: boolean } | null;
  /** The output meter: momentary loudness, LUFS. */
  meterLufs: number | null;
  /** The output level averaged over the last 3 s, LUFS. */
  levelLufs: number | null;
  /** macOS Reduce Motion: no pulse. */
  reduceMotion: boolean;
}

const clamp01 = (x: number) => Math.max(0, Math.min(1, x));
const level01 = (lufs: number | null) =>
  lufs === null || !Number.isFinite(lufs)
    ? 0
    : clamp01((lufs - LEVEL_FLOOR_LUFS) / (LEVEL_TOP_LUFS - LEVEL_FLOOR_LUFS));

/** One way a song is placed on the output timeline: a transition's deck (one source per
 * stretch between two jumps of its warp, EN-01), or a steady play. */
interface Source {
  map: TimeMap;
  /** Output times it covers. */
  from: number;
  to: number;
  /** The transition's start, or -∞ for a steady play (a transition's warp is preferred). */
  since: number;
  /** Which stretch of its deck's warp, counted from 0: after a jump the later one sounds. */
  piece: number;
  deck: DeckView | null;
  /** The transition it belongs to, and which side of it. */
  transition: TransitionDetailView | null;
  side: -1 | 1;
}

interface DeckState {
  track: string;
  detail: TrackDetailView | null;
  waveform: Waveform | null;
  sources: Source[];
  /** An added clip's role, and its stems (EN-02); null for a song as the set plays it. */
  role: ClipRole | null;
  only: Stem[] | null;
  /** Its vocal alone: laid over another song (a mashup). */
  voice: boolean;
}

/** The roles of clips a transition adds, each drawn as a road of its own (EN-02). */
const ADDED: ClipRole[] = ["tease", "acapella", "loop"];
/** Stem lanes, which a clip that names its stems plays only if it names them. */
const STEM_LANES: LaneKind[] = ["vocals", "drums", "bass", "other"];

/** The source that places the song at output time `u`, or null where it does not play. */
function sourceAt(d: DeckState, u: number): Source | null {
  let best: Source | null = null;
  for (const src of d.sources) {
    if (u < src.from || u > src.to || src.map.song(u) === null) continue;
    if (!best) best = src;
    else {
      // The most recent transition that has started by `u` wins; before any has, the earliest.
      const a = src.since <= u;
      const b = best.since <= u;
      if (
        (a && !b) ||
        (a === b && (a ? src.since > best.since : src.since < best.since)) ||
        (src.since === best.since && src.piece > best.piece)
      )
        best = src;
    }
  }
  return best;
}

/** The fader of a deck at `u` (0 where it does not play). */
function fader(d: DeckState, u: number): number {
  const src = sourceAt(d, u);
  if (!src) return 0;
  if (!src.deck) return 1;
  return clamp01(laneAt(src.deck.lanes.find((l) => l.param === "gain")?.points, u, 1));
}

/** Where each lane's sound mostly lies, Hz: how a filter sweep closes the zones (section 2.3). */
const LANE_HZ: Record<LaneKind, number> = {
  low: 90,
  bass: 90,
  mid: 900,
  other: 900,
  vocals: 1500,
  high: 6000,
  drums: 3000,
};

/** A second-order filter's gain at `hz` for the deck's high- and low-pass lanes at `u`. */
export function filterGain(deck: DeckView, u: number, hz: number): number {
  const at = (p: string) => {
    const pts = deck.lanes.find((l) => l.param === p)?.points;
    return pts && pts.length > 0 ? laneAt(pts, u, 0) : null;
  };
  let g = 1;
  const hp = at("hpf_hz");
  if (hp !== null && hp > 20) {
    const r = (hz / hp) ** 2;
    g *= r / Math.sqrt(1 + r * r);
  }
  const lp = at("lpf_hz");
  if (lp !== null && lp > 0 && lp < 20_000) {
    const r = (hz / lp) ** 2;
    g *= 1 / Math.sqrt(1 + r * r);
  }
  return g;
}

/** What of `lane` a clip plays (EN-02): a stem it does not name is silent; without stems the
 * mix plays if it names the drums and nothing otherwise, as the engine does (ADR 0025). */
export function clipPlays(only: Stem[] | null | undefined, lane: LaneKind): number {
  if (!only) return 1;
  if (STEM_LANES.includes(lane)) return only.includes(lane as Stem) ? 1 : 0;
  return only.includes("drums") ? 1 : 0;
}

/** Below this playing rate a varispeed deck's level follows the rate (the engine's
 * `engine.varispeed.fade_below_rate` default, EN-03). */
export const VARISPEED_FADE_BELOW = 0.25;

/** The deck's level from its varispeed at `u` (EN-03): 1 until the lane starts, then the rate
 * over VARISPEED_FADE_BELOW where it is slower than that; 0 stopped or backwards. */
export function rateLevel(deck: DeckView, u: number): number {
  const pts = deck.lanes.find((l) => l.param === "varispeed")?.points;
  const first = pts?.[0];
  if (!pts || !first || u < first[0]) return 1;
  return clamp01(laneAt(pts, u, 1) / VARISPEED_FADE_BELOW);
}

/** The deck's reverb send at `u`, 0..1 (EN-03). */
function washAt(src: Source, u: number): number {
  const pts = src.deck?.lanes.find((l) => l.param === "reverb_send")?.points;
  return pts && pts.length > 0 ? clamp01(laneAt(pts, u, 0)) : 0;
}

/** What the mixer lets through of `lane` at `u`: fader, band or stem, filter and varispeed. */
function through(src: Source, u: number, lane: LaneKind): number {
  return src.deck
    ? mixerGain(src.deck, u, lane) *
        filterGain(src.deck, u, LANE_HZ[lane]) *
        clipPlays(src.deck.sources, lane) *
        rateLevel(src.deck, u)
    : 1;
}

/** Steps per varispeed lane segment when its song time is integrated. */
const VARISPEED_STEPS = 24;

/**
 * A warp under a varispeed lane (EN-03, ADR 0025): from the lane's first point the deck reads
 * its song at the lane's rate (song seconds per output second) from where the warp had
 * reached, until the clip ends or the rate reaches 0 (a brake stops there; a spin-back's
 * backward part is not drawn). Points before the lane are kept; pieces after it are dropped
 * (no jump may follow it).
 */
export function underVarispeed(
  warp: Array<[number, number]>,
  lane: Array<[number, number]> | undefined,
): Array<[number, number]> {
  const first = lane?.[0];
  const last = warp[warp.length - 1];
  if (!lane || !first || !last || first[0] >= last[0]) return warp;
  const u0 = first[0];
  const s0 = warped(warp).song(u0);
  if (s0 === null) return warp;
  const out: Array<[number, number]> = warp.filter(([u]) => u < u0);
  out.push([u0, s0]);
  const end = last[0];
  // Integrate the rate (linear between the lane's points, held after the last) in small steps.
  const cuts = [...lane.map(([u]) => u).filter((u) => u > u0 && u < end), end];
  let u = u0;
  let s = s0;
  for (const b of cuts) {
    const h = (b - u) / VARISPEED_STEPS;
    for (let k = 0; k < VARISPEED_STEPS && h > 0; k++) {
      const r0 = laneAt(lane, u, 1);
      const r1 = laneAt(lane, u + h, 1);
      if (r1 <= 0) {
        // It stops inside this step: where the rate crosses 0.
        const f = r0 > 0 ? r0 / (r0 - r1) : 0;
        const stop = u + h * f;
        out.push([stop, s + (r0 * (stop - u)) / 2]);
        return out;
      }
      s += ((r0 + r1) / 2) * h;
      u += h;
      out.push([u, s]);
    }
  }
  return out;
}

/**
 * Sideways offset of every deck at output time `u`: 0 for a deck that is alone; otherwise
 * it moves out as its share of the summed faders falls, to MAX_OFFSET at no share. The curve
 * is squared, so the song that dominates stays near the centre and two equal songs overlap
 * (they slide through each other). Outgoing songs move left, incoming ones right. Depends on
 * the gain lanes only.
 */
function offsets(decks: DeckState[], u: number): number[] {
  // A song's vocal alone takes no share: it lies over the song it sings over (section 2.3).
  const gains = decks.map((d) => (d.voice ? 0 : fader(d, u)));
  const playing = decks.map((d) => !d.voice && sourceAt(d, u) !== null);
  const sounding = playing.filter(Boolean).length;
  const sum = gains.reduce((a, b) => a + b, 0);
  const out = decks.map((d, k) => {
    if (!playing[k] || sounding <= 1) return 0;
    const share = sum > 0 ? (gains[k] ?? 0) / sum : 1 / sounding;
    const side = sourceAt(d, u)?.side ?? 1;
    return side * MAX_OFFSET * (1 - share) ** 2;
  });
  // The body under a voice: the loudest other song sounding there.
  let body = -1;
  for (let k = 0; k < decks.length; k++)
    if (playing[k] && (body < 0 || (gains[k] ?? 0) > (gains[body] ?? 0))) body = k;
  return decks.map((d, k) => (d.voice ? (out[body] ?? 0) : (out[k] ?? 0)));
}

/** Whether deck `k` holds most of the mix, given every deck's offset (ties: the earlier deck).
 * A vocal laid over another song never leads (its words would be the body's). */
function leadsAt(offs: number[], k: number, states?: DeckState[]): boolean {
  if (states?.[k]?.voice) return false;
  const mine = Math.abs(offs[k] ?? 0);
  return offs.every(
    (o, j) =>
      j === k || !!states?.[j]?.voice || Math.abs(o) > mine || (Math.abs(o) === mine && j > k),
  );
}

/** A grid point of a song: its song time, kind, bar number and the next point's time. */
interface GridPoint {
  s: number;
  next: number;
  kind: LineKind;
  bar: number | null;
  /** Beat index inside its bar (0 on the bar's first beat), for beats and bars. */
  beat: number;
}

/** The song's sixteenth-note grid between song times `a` and `b`. */
function grid(d: TrackDetailView | null, a: number, b: number): GridPoint[] {
  const out: GridPoint[] = [];
  const beats = d?.beats ?? [];
  if (!d || beats.length < 2) {
    // No grid: a cut every 8 ms of music.
    const k0 = Math.ceil(Math.max(0, a) / GRIDLESS_STEP_S);
    const k1 = Math.floor(b / GRIDLESS_STEP_S);
    const perBeat = Math.round(GRIDLESS_BEAT_S / GRIDLESS_STEP_S);
    const perBar = Math.round(GRIDLESS_BAR_S / GRIDLESS_STEP_S);
    for (let k = k0; k <= k1; k++) {
      const kind: LineKind = k % perBar === 0 ? "bar" : k % perBeat === 0 ? "beat" : "sixteenth";
      out.push({
        s: k * GRIDLESS_STEP_S,
        next: (k + 1) * GRIDLESS_STEP_S,
        kind,
        bar: null,
        beat: Math.floor((k % perBar) / perBeat),
      });
    }
    return out;
  }
  const bpb = d.beats_per_bar ?? 4;
  const idx = beatIndex(d);
  const first = beats[0] ?? 0;
  const last = beats[beats.length - 1] ?? 0;
  const p0 = (beats[1] ?? first + 0.5) - first;
  const p1 = last - (beats[beats.length - 2] ?? last - 0.5);
  const beatTime = (i: number) =>
    i < 0
      ? first + i * p0
      : i >= beats.length
        ? last + (i - beats.length + 1) * p1
        : (beats[i] ?? 0);
  /** Bar number (or null) and beat-in-bar of beat `i`, continuing the grid past its ends. */
  const placeOf = (i: number): { bar: number | null; inBar: number } => {
    if (i >= 0 && i < beats.length) {
      const n = idx.bar[i] ?? -1;
      return { bar: n >= 0 ? n : null, inBar: idx.inBar[i] ?? 0 };
    }
    const anchor = i < 0 ? idx.first : idx.last;
    if (!anchor) return { bar: null, inBar: 0 };
    const rel = i - anchor.index;
    const inBar = ((rel % bpb) + bpb) % bpb;
    const bar = inBar === 0 ? anchor.bar + rel / bpb : null;
    return { bar: bar !== null && bar >= 1 ? bar : null, inBar };
  };
  // Beat indices that cover [a, b], extrapolating past the analysed grid at its end tempi.
  const lo = a < first ? Math.floor((a - first) / p0) - 1 : lowerBound(beats, a) - 1;
  const hi = b > last ? beats.length - 1 + Math.ceil((b - last) / p1) : lowerBound(beats, b);
  for (let i = lo; i <= hi; i++) {
    const s0 = beatTime(i);
    const s1 = beatTime(i + 1);
    if (s1 < 0) continue;
    const place = placeOf(i);
    const isBar = place.bar !== null || (i >= 0 && i < beats.length && (idx.bar[i] ?? -1) >= 0);
    for (let q = 0; q < 4; q++) {
      const s = s0 + ((s1 - s0) * q) / 4;
      if (s < a || s > b || s < 0) continue;
      out.push({
        s,
        next: s0 + ((s1 - s0) * (q + 1)) / 4,
        kind: q > 0 ? "sixteenth" : isBar ? "bar" : "beat",
        bar: q === 0 ? place.bar : null,
        beat: place.inBar,
      });
    }
  }
  return out;
}

interface BeatIndex {
  /** Bar number at each analysed beat, -1 where no bar starts. */
  bar: Int32Array;
  /** Beat index inside its bar at each analysed beat. */
  inBar: Int16Array;
  /** The first and last bar lines, to continue the grid from. */
  first: { index: number; bar: number } | null;
  last: { index: number; bar: number } | null;
}

const beatIndexCache = new WeakMap<TrackDetailView, BeatIndex>();

/** Bars and beats-in-bar of a song's analysed beats (cached per detail; derived, not state). */
function beatIndex(d: TrackDetailView): BeatIndex {
  const hit = beatIndexCache.get(d);
  if (hit) return hit;
  const n = d.beats.length;
  const bar = new Int32Array(n).fill(-1);
  const inBar = new Int16Array(n);
  let first: BeatIndex["first"] = null;
  let last: BeatIndex["last"] = null;
  for (const b of d.bars) {
    const i = lowerBound(d.beats, b.time_s - 0.002);
    if (i < n && Math.abs((d.beats[i] ?? 0) - b.time_s) < 0.002) {
      bar[i] = b.bar;
      if (!first) first = { index: i, bar: b.bar };
      last = { index: i, bar: b.bar };
    }
  }
  const bpb = d.beats_per_bar ?? 4;
  let since = -1;
  for (let i = 0; i < n; i++) {
    if ((bar[i] ?? -1) >= 0) since = i;
    inBar[i] = since >= 0 ? i - since : first ? (((i - first.index) % bpb) + bpb) % bpb : i % bpb;
  }
  const out = { bar, inBar, first, last };
  beatIndexCache.set(d, out);
  return out;
}

/** First index of `xs` (sorted) not below `x`. */
function lowerBound(xs: number[], x: number): number {
  let lo = 0;
  let hi = xs.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((xs[mid] ?? 0) < x) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

const BASE: Record<LineKind, number> = { sixteenth: 0.5, beat: 0.75, bar: 1 };

/** Brightness of a line `z` seconds ahead: dimmer with distance, gone 3 s behind, LOD fades. */
function brightness(kind: LineKind, z: number): number {
  if (z < -BEHIND_S || z > AHEAD_S) return 0;
  const along = z < 0 ? 1 + z / BEHIND_S : 1 - 0.75 * (z / AHEAD_S);
  const lod =
    kind === "sixteenth"
      ? clamp01((BEATS_ONLY_S - z) / LOD_FADE_S)
      : kind === "beat"
        ? clamp01((BARS_ONLY_S - z) / LOD_FADE_S)
        : 1;
  return BASE[kind] * along * lod;
}

/** The echo's delay, in beats of the song (the planner's default, `echo_delay_beats`). */
export const ECHO_DELAY_BEATS = 0.75;
/** Repeats fainter than this are not drawn. */
const ECHO_FLOOR = 0.08;
/** At most this many repeats of one line. */
const ECHO_REPEATS = 6;

/**
 * The echo of one line: fainter copies trailing it at the echo's spacing, each the line times
 * the send and the feedback so far, placed in output time where they will sound (section 2.3:
 * computed from the timeline's lanes, not animated).
 */
function echoesOf(
  states: DeckState[],
  k: number,
  src: Source,
  g: GridPoint,
  u: number,
  t: number,
  zones: Zones,
): Ridge[] {
  const deck = src.deck;
  if (!deck) return [];
  const sendPts = deck.lanes.find((l) => l.param === "echo_send")?.points;
  if (!sendPts || sendPts.length === 0) return [];
  const send = clamp01(laneAt(sendPts, u, 0));
  if (send < ECHO_FLOOR) return [];
  const fb = clamp01(laneAt(deck.lanes.find((l) => l.param === "echo_feedback")?.points, u, 0.5));
  const bpm = deck.played_bpm ?? deck.native_bpm ?? 120;
  const delay = (ECHO_DELAY_BEATS * 60) / Math.max(40, bpm);
  const out: Ridge[] = [];
  let amp = send;
  for (let n = 1; n <= ECHO_REPEATS && amp >= ECHO_FLOOR; n++, amp *= fb) {
    const v = u + n * delay;
    const z = v - t;
    if (z > AHEAD_S) break;
    const light = brightness(g.kind, z) * amp;
    if (light <= 0) continue;
    out.push({
      deck: k,
      u: v,
      z,
      s: g.s,
      kind: g.kind,
      bar: null,
      zones: zones.map((h) => h * amp) as Zones,
      brightness: light,
      offset: offsets(states, v)[k] ?? 0,
      fullWidth: false,
      echo: n,
      sung: 0,
      wash: washAt(src, v),
    });
  }
  return out;
}

/** "intro", "full", "quiet", "outro": a section's coarse role, for analyses without labels. */
export const SECTION_WORDS: Record<SectionRole, string> = {
  intro: "intro",
  high: "full",
  low: "quiet",
  outro: "outro",
};

/** A section's name in song terms (AN-02), as the road names it. */
export const LABEL_WORDS: Record<SectionKind, string> = {
  intro: "intro",
  verse: "verse",
  hook: "hook",
  bridge: "bridge",
  breakdown: "breakdown",
  build: "build",
  drop: "drop",
  outro: "outro",
};

/** What the road calls a section: its label (SH-10), else its coarse role. */
export const sectionWord = (sec: SectionView): string =>
  sec.label ? LABEL_WORDS[sec.label.kind] : SECTION_WORDS[sec.role];

/** A warp's stretches between its jumps (EN-01: a jump is two points at one output time). */
export function warpPieces(warp: Array<[number, number]>): Array<Array<[number, number]>> {
  const out: Array<Array<[number, number]>> = [];
  let cur: Array<[number, number]> = [];
  for (const p of warp) {
    const last = cur[cur.length - 1];
    if (last && p[0] === last[0] && p[1] !== last[1]) {
      out.push(cur);
      cur = [];
    }
    cur.push(p);
  }
  if (cur.length > 0) out.push(cur);
  return out.filter((x) => x.length >= 2);
}

/** A jump inside a deck's warp: output time, and the song times it leaves and lands on. */
export interface Jump {
  u: number;
  from: number;
  to: number;
  /** Which pass of a loop starts here (2 for the first repeat) and how many passes the loop
   * plays: consecutive jumps back to the same place are one loop. */
  pass: number;
  passes: number;
}

/** The jumps of a deck's warp, with each loop's passes counted. */
export function jumpsOf(warp: Array<[number, number]>): Jump[] {
  const raw: { u: number; from: number; to: number }[] = [];
  for (let k = 1; k < warp.length; k++) {
    const p = warp[k - 1];
    const q = warp[k];
    if (p && q && p[0] === q[0] && p[1] !== q[1]) raw.push({ u: p[0], from: p[1], to: q[1] });
  }
  const out: Jump[] = [];
  let i = 0;
  while (i < raw.length) {
    let j = i;
    while (j + 1 < raw.length && Math.abs((raw[j + 1]?.to ?? 0) - (raw[i]?.to ?? 0)) < 0.001)
      j += 1;
    const passes = j - i + 2;
    for (let k = i; k <= j; k++) {
      const r = raw[k];
      if (r) out.push({ ...r, pass: k - i + 2, passes });
    }
    i = j + 1;
  }
  return out;
}

/** Whether song time `s` lies inside one of the song's vocal lines. */
function sungAt(d: TrackDetailView | null, s: number): boolean {
  const lines = d?.vocals?.lines;
  if (!lines) return false;
  let lo = 0;
  let hi = lines.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((lines[mid]?.[1] ?? 0) <= s) lo = mid + 1;
    else hi = mid;
  }
  const l = lines[lo];
  return !!l && s >= l[0] && s < l[1];
}

function decksOf(input: SceneInput): DeckState[] {
  const byTrack = new Map<string, DeckState>();
  // A song as the set plays it is one deck by its track; a clip a transition added is a deck
  // of its own (the same song may play twice at once, EN-02).
  const deck = (
    track: string,
    dv: DeckView | null = null,
    tr: TransitionDetailView | null = null,
  ) => {
    const added = dv && ADDED.includes(dv.role) ? dv : null;
    const key = added ? `${track}|${added.role}|${tr?.id ?? ""}|${added.warp[0]?.[0] ?? 0}` : track;
    let d = byTrack.get(key);
    if (!d) {
      const only = added?.sources ?? null;
      d = {
        track,
        detail: input.visuals.details.get(track) ?? null,
        waveform: input.visuals.waveforms.get(track) ?? null,
        sources: [],
        role: added?.role ?? null,
        only,
        voice: !!only && only.length === 1 && only[0] === "vocals",
      };
      byTrack.set(key, d);
    }
    return d;
  };
  const ordered = [...input.transitions].sort((a, b) => a.start_s - b.start_s);
  for (const tr of ordered) {
    tr.decks.forEach((dv, k) => {
      const vari = dv.lanes.find((l) => l.param === "varispeed")?.points;
      const pieces = warpPieces(dv.warp);
      // A varispeed lane (EN-03) takes over the stretch it starts in; none may follow it.
      const at = vari?.[0]?.[0];
      const n0 =
        at === undefined
          ? -1
          : pieces.findIndex((p) => (p[0]?.[0] ?? 0) <= at && at < (p[p.length - 1]?.[0] ?? 0));
      const placed =
        n0 < 0 ? pieces : [...pieces.slice(0, n0), underVarispeed(pieces[n0] ?? [], vari)];
      placed.forEach((piece, n) => {
        const first = piece[0];
        const last = piece[piece.length - 1];
        if (!first || !last) return;
        deck(dv.track, dv, tr).sources.push({
          map: warped(piece),
          from: first[0],
          to: last[0],
          since: tr.start_s,
          piece: n,
          deck: dv,
          transition: tr,
          // Outgoing to the left; the incoming song and what it brings (a tease) from the right;
          // an added clip of the outgoing song stays on its side.
          side: k === 0 || (k > 1 && dv.track === tr.from) ? -1 : 1,
        });
      });
    });
  }
  const p = input.playing;
  if (p) {
    deck(p.track).sources.push({
      map: steady(p.at, p.position, p.rate),
      from: p.from ?? Number.NEGATIVE_INFINITY,
      to: p.until ?? Number.POSITIVE_INFINITY,
      since: Number.NEGATIVE_INFINITY,
      piece: 0,
      deck: null,
      transition: null,
      // The song playing gives way to the left of anything that sounds beside it (a tease).
      side: -1,
    });
  }
  return [...byTrack.values()];
}

/** The song-time range one source covers inside output times [a, b]. */
function songRangeOf(src: Source, a: number, b: number): [number, number] | null {
  const x = Math.max(a, src.from);
  const y = Math.min(b, src.to);
  if (x > y) return null;
  const sx = src.map.song(x);
  const sy = src.map.song(y);
  if (sx === null || sy === null) return null;
  return [Math.min(sx, sy), Math.max(sx, sy)];
}

/** Output time of song time `s` through `src`, if `src` is what sounds there. */
function outputVia(d: DeckState, src: Source, s: number): number | null {
  const u = src.map.output(s);
  if (u === null || u < src.from || u > src.to) return null;
  return sourceAt(d, u) === src ? u : null;
}

/** Every output time song time `s` sounds at on this deck (more than one inside a loop). */
function outputsOf(d: DeckState, s: number): number[] {
  const out: number[] = [];
  for (const src of d.sources) {
    const u = outputVia(d, src, s);
    if (u !== null) out.push(u);
  }
  return out;
}

function zoneHeights(
  w: Waveform | null,
  zones: SceneDeck["zones"],
  src: Source,
  u: number,
  s0: number,
  s1: number,
): Zones {
  const out: Zones = [0, 0, 0, 0];
  if (!w) return out;
  const spp = secondsPerPoint(w);
  const end = w.points * spp;
  if (s1 < 0 || s0 > end) return out;
  zones.forEach((kind, k) => {
    const lane = w.lanes.find((l) => l.kind === kind);
    if (!lane) return;
    const peak = peakOver(lane.data, s0 / spp, s1 / spp) / 255;
    out[k] = peak * through(src, u, kind);
  });
  return out;
}

/** Describes the show at output time `input.t`. Pure: same input, same output. */
export function describeScene(input: SceneInput): Scene {
  const t = input.t;
  const states = decksOf(input);
  const decks: SceneDeck[] = states.map((d) => {
    const stems = d.waveform?.lanes.some((l) => l.kind === "vocals" || l.kind === "drums") ?? false;
    return {
      track: d.track,
      zones: stems ? STEM_ZONES : BAND_ZONES,
      stems,
      role: d.role,
      sources: d.only,
      voice: d.voice,
    };
  });
  const a = t - BEHIND_S;
  const b = t + AHEAD_S;
  const ridges: Ridge[] = [];
  const labels: Label[] = [];
  states.forEach((d, k) => {
    const deck = decks[k];
    if (!deck) return;
    for (const via of d.sources) {
      const range = songRangeOf(via, a, b);
      if (!range) continue;
      emitSource(d, k, deck, via, range);
    }
  });
  function emitSource(
    d: DeckState,
    k: number,
    deck: SceneDeck,
    via: Source,
    range: [number, number],
  ) {
    for (const g of grid(d.detail, range[0], range[1])) {
      const u = outputVia(d, via, g.s);
      if (u === null || u < a || u > b) continue;
      const z = u - t;
      if (z > BEATS_ONLY_S + LOD_FADE_S && g.kind === "sixteenth") continue;
      if (z > BARS_ONLY_S + LOD_FADE_S && g.kind !== "bar") continue;
      const light = brightness(g.kind, z);
      if (light <= 0) continue;
      const src = via;
      const offs = offsets(states, u);
      const offset = offs[k] ?? 0;
      const zones = zoneHeights(d.waveform, deck.zones, src, u, g.s, g.next);
      ridges.push({
        deck: k,
        u,
        z,
        s: g.s,
        kind: g.kind,
        bar: g.bar,
        zones,
        brightness: light,
        offset,
        // A silent song's bar lines do not cross the road.
        fullWidth: g.kind === "bar" && fader(d, u) > 0.02,
        echo: 0,
        sung: sungAt(d.detail, g.s) ? through(src, u, "vocals") : 0,
        wash: washAt(src, u),
      });
      ridges.push(...echoesOf(states, k, src, g, u, t, zones));
      // Words for the song that holds most of the mix there (two sets would cross the road).
      const leads = leadsAt(offs, k, states);
      if (leads && g.kind === "bar" && g.bar !== null && (g.bar - 1) % BAR_LABEL_EVERY === 0) {
        if (z >= 0 && z <= LABEL_AHEAD_S)
          labels.push({
            kind: "bar",
            text: String(g.bar),
            deck: k,
            u,
            z,
            offset,
            side: "left",
            opacity: clamp01(light) * clamp01(z / LABEL_LEAVE_S),
          });
      }
    }
    // Where a loop starts again (EN-01): a repeat mark at the road's right edge. It takes the
    // place of a section's name at the same seam (a section heard again is no news).
    const seams: number[] = [];
    if (via.deck && via.piece > 0) {
      for (const j of jumpsOf(via.deck.warp)) {
        if (Math.abs(j.u - via.from) > 1e-9) continue;
        const u = j.u;
        if (u - t < 0 || u - t > LABEL_AHEAD_S || sourceAt(d, u) !== via) continue;
        const offs = offsets(states, u);
        if (!leadsAt(offs, k, states)) continue;
        seams.push(u);
        labels.push({
          kind: "repeat",
          text: `↻ ${j.pass} of ${j.passes}`,
          deck: k,
          u,
          z: u - t,
          offset: offs[k] ?? 0,
          side: "right",
          opacity: labelOpacity(u),
        });
      }
    }
    for (const sec of d.detail?.sections ?? []) {
      const u = outputVia(d, via, sec.start_s);
      if (u === null || u - t < 0 || u - t > LABEL_AHEAD_S) continue;
      if (seams.some((x) => Math.abs(x - u) < 0.05)) continue;
      const offs = offsets(states, u);
      const offset = offs[k] ?? 0;
      if (!leadsAt(offs, k, states)) continue;
      labels.push({
        kind: "section",
        text: sectionWord(sec),
        deck: k,
        u,
        z: u - t,
        offset,
        side: "right",
        opacity: labelOpacity(u),
      });
    }
  }
  // What an added clip is, where it starts (SH-10, EN-02): a tease, a voice, a loop, at the
  // right edge of its own road. It takes the place of a section's name at the same point, as a
  // repeat mark does (one word at a time on that edge).
  const clipAt: number[] = [];
  states.forEach((d, k) => {
    if (!d.role) return;
    const first = d.sources.reduce<Source | null>(
      (x, src) => (x === null || src.from < x.from ? src : x),
      null,
    );
    if (!first) return;
    const u = first.from;
    if (u - t < 0 || u - t > LABEL_AHEAD_S) return;
    clipAt.push(u);
    labels.push({
      kind: "clip",
      text: CLIP_WORDS[d.voice ? "acapella" : d.role],
      deck: k,
      u,
      z: u - t,
      offset: offsets(states, u)[k] ?? 0,
      side: "right",
      opacity: labelOpacity(u),
    });
  });
  function labelOpacity(u: number): number {
    return clamp01(1 - Math.max(0, u - t) / (LABEL_AHEAD_S + 2)) * clamp01((u - t) / LABEL_LEAVE_S);
  }
  const words = labels.filter(
    (l) => l.kind !== "section" || !clipAt.some((u) => Math.abs(u - l.u) < CLIP_WORD_S),
  );
  ridges.sort((x, y) => y.z - x.z || x.deck - y.deck);
  words.sort((x, y) => y.z - x.z || x.deck - y.deck || x.kind.localeCompare(y.kind));
  return {
    t,
    decks,
    ridges,
    gate: gateOf(input, states),
    labels: words,
    pulse: pulseOf(input, states),
    horizon: level01(input.levelLufs),
    landing: landingOf(input),
    strip: stripOf(input, states),
  };
}

/** Techniques that declare a moment (TX-02 makes this part of every technique). */
const MOMENT_TEMPLATES: TemplateKind[] = ["cut_on_one"];

function landingOf(input: SceneInput): number {
  if (input.reduceMotion) return 0;
  for (const tr of input.transitions) {
    if (!MOMENT_TEMPLATES.includes(tr.template)) continue;
    const bpm = tr.decks[1]?.played_bpm ?? tr.decks[1]?.native_bpm ?? 120;
    const beat = 60 / Math.max(40, bpm);
    const dt = input.t - tr.pivot_s;
    if (dt >= 0 && dt < beat) return 1 - dt / beat;
  }
  return 0;
}

/** A section's name this close to where an added clip starts gives way to the clip's, s. */
const CLIP_WORD_S = 1;
/** What the road calls an added clip (SH-10). */
export const CLIP_WORDS: Record<ClipRole, string> = {
  outgoing: "",
  incoming: "",
  tease: "tease",
  acapella: "voice",
  loop: "loop",
};

/** The deck with the largest fader at `t`, if any plays (a vocal laid over another song is
 * not the song playing). */
function loudest(states: DeckState[], t: number): number | null {
  let best: number | null = null;
  let g = -1;
  states.forEach((d, k) => {
    if (d.voice || !sourceAt(d, t)) return;
    const f = fader(d, t);
    if (f > g) {
      g = f;
      best = k;
    }
  });
  return best;
}

function pulseOf(input: SceneInput, states: DeckState[]): Pulse {
  const t = input.t;
  const k = loudest(states, t);
  const d = k === null ? null : states[k];
  const offset = k === null ? 0 : (offsets(states, t)[k] ?? 0);
  const level = level01(input.meterLufs);
  if (!d || input.reduceMotion) return { level, kick: 0, offset };
  const src = sourceAt(d, t);
  const s = src?.map.song(t);
  if (!src || s === undefined || s === null) return { level, kick: 0, offset };
  // The beats around now, in output time (through the stretch that sounds now: inside a loop
  // a song time sounds more than once).
  const pts = grid(d.detail, s - 2, s + 0.01).filter((g) => g.kind !== "sixteenth");
  for (let i = pts.length - 1; i >= 0; i--) {
    const g = pts[i];
    if (!g) continue;
    const u = src.map.output(g.s);
    if (u === null || u > t + 1e-9) continue;
    const dt = t - u;
    if (dt > PULSE_DECAY_S) break;
    const nextU = src.map.output(g.next + (g.next - g.s) * 3) ?? u + 0.5;
    // One beat, in output seconds.
    const period = nextU - u;
    const fast = period > 0 && 60 / period > PULSE_MAX_BPM;
    if (fast && g.beat !== 0 && g.beat !== 2) break;
    const size = g.kind === "bar" ? PULSE_BAR : PULSE_BEAT;
    return { level, kick: size * (1 - dt / PULSE_DECAY_S), offset };
  }
  return { level, kick: 0, offset };
}

function gateOf(input: SceneInput, states: DeckState[]): Gate | null {
  const n = input.next;
  const tr = n ? input.transitions.find((x) => x.id === n.id) : undefined;
  if (!n || !tr) return null;
  const z = tr.start_s - input.t;
  if (z < -BEHIND_S || z > AHEAD_S) return null;
  // Bars of the outgoing song between now and the gate.
  const out = states.find((d) => d.track === tr.decks[0]?.track);
  let bars: number | null = null;
  if (out?.detail && out.detail.bars.length > 0) {
    bars = 0;
    for (const bar of out.detail.bars) {
      // Every time the bar sounds (a loop plays it again).
      for (const u of outputsOf(out, bar.time_s))
        if (u > input.t && u <= tr.start_s + 1e-6) bars += 1;
    }
  }
  return {
    id: tr.id,
    u: tr.start_s,
    z,
    template: tr.template,
    label: techniqueName(tr.spec),
    barsUntil: z >= 0 ? bars : null,
    inS: Math.max(0, z),
    skipping: n.skipping,
  };
}

function stripOf(input: SceneInput, states: DeckState[]): Strip | null {
  const k = loudest(states, input.t);
  const d = k === null ? null : states[k];
  if (!d) return null;
  const s = sourceAt(d, input.t)?.map.song(input.t);
  const duration = d.detail?.track.duration_s ?? null;
  if (s === undefined || s === null || duration === null) return null;
  const leaving = input.transitions
    .filter((x) => x.decks[0]?.track === d.track && x.start_s >= input.t - BEHIND_S)
    .sort((x, y) => x.start_s - y.start_s)[0];
  return {
    track: d.track,
    position: s,
    duration,
    exit: leaving ? leaving.spec.outgoing_s : null,
  };
}

/** What the words over the show need at output time `input.t` (SH-04): no ridges, so it is
 * cheap enough to ask for ten times a second beside the drawing. */
export interface Glance {
  /** The song holding most of the mix, its song time and how fast it plays (song s per output s). */
  lead: { track: string; position: number; rate: number | null } | null;
  strip: Strip | null;
  gate: Gate | null;
  /** Each song sounding now and its share of the mix (its fader against the sum), in deck order. */
  shares: { track: string; share: number }[];
}

/** The facts the title block, the countdown and the song strip show. Pure. */
export function glance(input: SceneInput): Glance {
  const t = input.t;
  const states = decksOf(input);
  const k = loudest(states, t);
  const d = k === null ? null : states[k];
  const src = d ? sourceAt(d, t) : null;
  const position = src?.map.song(t) ?? null;
  let lead: Glance["lead"] = null;
  if (d && src && position !== null) {
    // A one-sided difference at the song's first or last moment (a cut lands at its start);
    // inside a stretch shorter than half a second (a roll's last passes, SH-11), a closer one.
    const slope = (h: number) => {
      const before = src.map.song(t - h);
      const after = src.map.song(t + h);
      const span = (before === null ? 0 : h) + (after === null ? 0 : h);
      return span > 0 ? ((after ?? position) - (before ?? position)) / span : null;
    };
    lead = { track: d.track, position, rate: slope(0.25) ?? slope(0.02) };
  }
  const gains = states.map((x) => (sourceAt(x, t) ? fader(x, t) : 0));
  const sum = gains.reduce((x, y) => x + y, 0);
  const shares = states
    .map((x, j) => ({
      track: x.track,
      share: sum > 0 ? (gains[j] ?? 0) / sum : 0,
      on: !!sourceAt(x, t),
    }))
    .filter((x) => x.on)
    .map(({ track, share }) => ({ track, share }));
  return { lead, strip: stripOf(input, states), gate: gateOf(input, states), shares };
}

/** The frozen frame a URL asks for: `?at=<seconds>&hold=1` (section 3). */
export function frozenAt(search: string): { at: number | null; hold: boolean } {
  const q = new URLSearchParams(search);
  const raw = q.get("at");
  const at = raw === null || raw.trim() === "" ? null : Number(raw);
  return { at: at !== null && Number.isFinite(at) ? at : null, hold: q.get("hold") === "1" };
}
