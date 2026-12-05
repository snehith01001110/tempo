// The DJ's choices as moments inside the show (SH-05, `docs/m10/4-show.md` section 2.4): a pure
// function of the transitions the status names, their details and the heard time, as M9's
// director is (`ui/src/display/director.ts`). What it returns is drawn as words over the
// scene: the candidate tiles at the horizon, one caption, the result chip; the landing of a
// moment is drawn by the scene itself (`landing` in `scene.ts`). All timing constants are here.

import type {
  Cause,
  MeasuredView,
  SongLink,
  TemplateKind,
  TrackDetailView,
  TransitionDetailView,
} from "../api/types.gen.ts";
import { letterCode, parseKeyCode } from "../design/keys.ts";
import { familyName, saysOverlap, techniqueHow, techniqueName } from "../display/techniques.ts";
import { where } from "../display/words.ts";
import { laneAt } from "../waveform/data.ts";

/** The candidate tiles stay this long after a choice is made or changes, s. */
export const TILES_S = 6;
/** ...rising for the first part, two sinking in the second, the chosen one staying after. */
export const TILES_RISE_S = 2;
export const TILES_CHOOSE_S = 4;
/** The technique and why: this long before the gate, for CAPTION_S. */
export const WHY_LEAD_S = 20;
export const CAPTION_S = 6;
/** A vocal clip quieter than this fader is not named in the caption. */
const VOICE_MIN = 0.05;
/** With less warning than this, no tiles: the caption says what comes, at once. */
export const SHORT_WARNING_S = 8;
/** The result chip stays this long after a transition ends, s. */
export const CHIP_S = 6;
/** The level gate and the beat gate of the chip's words (ADR 0022's S2 and S8). */
export const HOLE_LU_MAX = 3;
export const BEAT_MS_MAX = 12;

/** Techniques that declare a moment (a drop, a cut, a reset): their landing is shown. The cut
 * and TX-09's big moments declare one. */
export const DECLARES_MOMENT: Record<TemplateKind, boolean> = {
  blend_bass_swap: false,
  quick_blend: false,
  tempo_ramp_blend: false,
  echo_out: false,
  filter_fade: false,
  cut_on_one: true,
  plain_crossfade: false,
  vocal_safe_blend: false,
  part_swap: false,
  drums_bridge: false,
  acapella_bridge: false,
  mashup_passage: false,
  half_double_time: false,
  tease_recall: false,
  loop_in: false,
  echo_hold: true,
  reverb_wash: true,
  roll_drop: true,
  drop_swap: true,
  double_drop: true,
  reset: true,
};

/** What the moments are worked out from: one transition as the status and its detail say. */
export interface MomentTransition {
  id: string;
  recipe: string;
  start_s: number;
  end_s: number;
  outgoing_end_s: number;
  template: TemplateKind;
  from: string;
  to: string;
  /** What links its incoming song to the set (TX-11), as the status or the detail says. */
  link: SongLink | null;
  /** Its detail, once fetched. */
  detail: TransitionDetailView | null;
}

export interface MomentsInput {
  /** Heard output time, s. */
  t: number;
  /** The next transition: the pending skip's, or the planned one. */
  next: MomentTransition | null;
  /** A pending skip, and whether it was moved sooner. */
  skip: { sooner: boolean } | null;
  running: MomentTransition | null;
  last: MomentTransition | null;
  /** Heard time at which the next transition's current recipe was first seen. */
  recipeSince: number | null;
  /** The songs' details, for names, tempo, key and where a song is left. */
  details: Map<string, TrackDetailView>;
  /** Names of songs the details do not have yet. */
  names?: Map<string, string>;
  /** How a key lift names its keys: Open Key codes (the default) or number-and-letter codes,
   * as the console's key notation says. */
  keyCodes?: "open_key" | "letter";
}

export interface Tile {
  track: string;
  title: string;
  bpm: number | null;
  key: string | null;
  chosen: boolean;
  /** The planner's step cost for this song (lower is better); null without a shortlist. */
  cost: number | null;
}

export interface Tiles {
  /** Up to three candidates, cheapest first; the chosen one among them. */
  tiles: Tile[];
  /** How many songs the planner weighed for this step (the shortlist's length, at least 1). */
  considered: number;
  /** rise: all coming up; choose: the others sinking; stay: the chosen one alone. */
  phase: "rise" | "choose" | "stay";
  /** 0..1 through the phase. */
  progress: number;
  /** "chosen for what follows", "Requested", "Host pick", or nothing. */
  note: string | null;
}

export type CaptionKind = "skip" | "why" | "link" | "mixing";

export interface Caption {
  kind: CaptionKind;
  text: string;
}

export interface Mixing {
  /** The technique in words. */
  technique: string;
  /** The bar of the transition now, from 1, and how many it has. */
  bar: number;
  of: number;
  from: string;
  to: string;
  /** The incoming song's share of the mix, 0..1. */
  share: number;
  /** A song's vocal laid over the other's music now (a mashup, SH-10): whose is whose. */
  voice: { voice: string; music: string } | null;
}

export interface Chip {
  id: string;
  template: TemplateKind;
  /** The technique in words. */
  label: string;
  /** Each measured number in words, pass or miss; empty until it is measured. */
  checks: { text: string; pass: boolean }[];
}

export interface Moments {
  tiles: Tiles | null;
  /** One caption at a time: the mix running, else a skip, else why, then the link. */
  caption: Caption | null;
  mixing: Mixing | null;
  chip: Chip | null;
}

const clamp01 = (x: number) => Math.max(0, Math.min(1, x));

const titleOf = (i: MomentsInput, id: string) => {
  const t = i.details.get(id)?.track;
  return t ? t.title?.trim() || t.name : (i.names?.get(id) ?? id.slice(0, 8));
};

/** "Requested", "Host pick": choices the DJ did not make itself, which show no candidates. */
function causeNote(c: Cause | undefined): string | null {
  if (c === "request") return "Requested";
  if (c === "nudge") return "Host pick";
  return null;
}

const isSkip = (c: Cause | undefined) => c === "skip" || c === "sooner" || c === "dead_air";

function tilesOf(i: MomentsInput): Tiles | null {
  const n = i.next;
  if (!n || i.recipeSince === null || i.skip) return null;
  const d = n.detail;
  if (d && isSkip(d.cause)) return null;
  // Too little warning for the tiles: the caption says it at once.
  if (n.start_s - i.recipeSince < SHORT_WARNING_S) return null;
  const since = i.t - i.recipeSince;
  if (since < 0 || since >= TILES_S || i.t >= n.start_s) return null;
  const note = causeNote(d?.cause);
  const tile = (track: string, chosen: boolean, cost: number | null = null): Tile => {
    const t = i.details.get(track)?.track;
    return {
      track,
      title: titleOf(i, track),
      bpm: t?.bpm ?? null,
      key: t?.key ?? null,
      chosen,
      cost,
    };
  };
  let tiles: Tile[];
  const considered = Math.max(1, d?.shortlist.length ?? 1);
  if (note || !d || d.shortlist.length <= 1) tiles = [tile(n.to, true)];
  else {
    const sorted = [...d.shortlist].sort((a, b) => a.cost - b.cost);
    const chosen = sorted.find((c) => c.chosen) ?? sorted[0];
    const others = sorted.filter((c) => c !== chosen).slice(0, 2);
    tiles = [chosen, ...others]
      .filter((c): c is NonNullable<typeof c> => c !== undefined)
      .sort((a, b) => a.cost - b.cost)
      .map((c) => tile(c.track, c === chosen, c.cost));
  }
  const phase = since < TILES_RISE_S ? "rise" : since < TILES_CHOOSE_S ? "choose" : "stay";
  const progress =
    phase === "rise"
      ? since / TILES_RISE_S
      : phase === "choose"
        ? (since - TILES_RISE_S) / (TILES_CHOOSE_S - TILES_RISE_S)
        : (since - TILES_CHOOSE_S) / (TILES_S - TILES_CHOOSE_S);
  const forWhatFollows = !note && d && (d.chosen_rank ?? 0) > 0 ? "chosen for what follows" : null;
  return {
    tiles,
    considered: note ? 1 : considered,
    phase,
    progress: clamp01(progress),
    note: note ?? forWhatFollows,
  };
}

/** The transition's name in words, with its parameters once its detail is known. */
const nameOf = (n: MomentTransition) =>
  n.detail ? techniqueName(n.detail.spec) : familyName(n.template);

/** The why caption's words fit one line of the caption (900 px at 22 px) up to this many
 * characters; past it, where the song is left gives way to what the technique does. */
export const WHY_MAX_CHARS = 84;

/** "Long blend, bass swap over 16 bars: the bass swaps late, leaving at bar 89, full";
 * "Tease and recall: 4 bars of the next song's hook without its voice, 16 bars ahead" (what
 * the planner chose in words, SH-10; where it leaves is left out when the line is full). */
export function whyText(i: MomentsInput, n: MomentTransition): string {
  const d = n.detail;
  const label = nameOf(n);
  if (!d) return label;
  const from = i.details.get(n.from) ?? null;
  const bpb = from?.beats_per_bar ?? 4;
  const bars = saysOverlap(d.spec.template) ? Math.round(d.spec.length_beats / bpb) : 0;
  const how = techniqueHow(d.spec, { a: "this song", b: "the next song", beatsPerBar: bpb });
  const at = where(from, d.spec.outgoing_s, d.exit_point, false);
  const what = `${label}${bars > 0 ? ` over ${bars} ${bars === 1 ? "bar" : "bars"}` : ""}${
    how ? `: ${how}` : ""
  }`;
  const whole = `${what}${at ? `, leaving at ${at}` : ""}`;
  return whole.length <= WHY_MAX_CHARS ? whole : what;
}

/** When the why caption shows for the next transition: [from, to) in heard time, or null. */
export function whyWindow(i: MomentsInput): [number, number] | null {
  const n = i.next;
  if (!n || i.skip) return null;
  const since = i.recipeSince ?? Number.NEGATIVE_INFINITY;
  const warning = n.start_s - since;
  if (warning < SHORT_WARNING_S) return [since, n.start_s];
  // After the tiles, if the choice was made (or changed) inside the usual window.
  const begin = Math.max(n.start_s - WHY_LEAD_S, since + TILES_S);
  if (begin >= n.start_s) return null;
  return [begin, Math.min(n.start_s, begin + CAPTION_S)];
}

/** "‘night’", "‘night’ and ‘city’", "‘a’, ‘b’ and ‘c’". */
function quoted(words: string[]): string {
  const q = words.map((w) => `‘${w}’`);
  const last = q.pop();
  return q.length ? `${q.join(", ")} and ${last}` : (last ?? "");
}

/** At most `WHY_MAX_CHARS`, cut with an ellipsis: the caption never wraps. */
const oneLine = (s: string) =>
  s.length <= WHY_MAX_CHARS ? s : `${s.slice(0, WHY_MAX_CHARS - 1).trimEnd()}…`;

/**
 * A link that helped choose the incoming song (TX-11, ADR 0036) in one line (SH-10): "Both
 * say ‘night’", "Two from Northern Lamps", "A run from the 1980s", "Key lift +2 semitones (1m →
 * 3m)", "A change: slower and fewer drums". Null with no link, or a title word link with no
 * word. Pure.
 */
export function linkText(
  link: SongLink | null | undefined,
  keyCodes: "open_key" | "letter" = "open_key",
): string | null {
  if (!link) return null;
  const words = link.words.map((w) => w.trim()).filter((w) => w.length > 0);
  switch (link.kind) {
    case "title_word": {
      // As many of the shared words as fit the line, in the record's order.
      for (let n = words.length; n > 1; n--) {
        const s = `Both say ${quoted(words.slice(0, n))}`;
        if (s.length <= WHY_MAX_CHARS) return s;
      }
      return words[0] ? oneLine(`Both say ${quoted(words.slice(0, 1))}`) : null;
    }
    case "double":
      return oneLine(words[0] ? `Two from ${words[0]}` : "Two in a row from one artist");
    case "era":
      return words[0] ? `A run from the ${words[0]}` : "A run from one decade";
    case "lift": {
      const step = Math.abs(Number.parseInt(words[0] ?? "", 10));
      const by =
        Number.isFinite(step) && step > 0
          ? ` +${step} ${step === 1 ? "semitone" : "semitones"}`
          : "";
      const code = (c: string | undefined) => {
        if (!c) return null;
        const p = parseKeyCode(c);
        return p && keyCodes === "letter" ? letterCode(p) : c;
      };
      const [a, b] = [code(words[1]), code(words[2])];
      return `Key lift${by}${a && b ? ` (${a} → ${b})` : ""}`;
    }
    case "contrast":
      return words.length ? oneLine(`A change: ${words.slice(0, 2).join(" and ")}`) : "A change";
  }
}

/**
 * When the link caption shows for the next transition: [from, to) in heard time, or null. It
 * follows the why caption for as long, and ends at the gate; without room after the why (a
 * late choice, a skip) or without a link, none.
 */
export function linkWindow(i: MomentsInput): [number, number] | null {
  const n = i.next;
  if (!n?.link) return null;
  const w = whyWindow(i);
  if (!w || w[1] >= n.start_s) return null;
  return [w[1], Math.min(n.start_s, w[1] + CAPTION_S)];
}

function mixingOf(i: MomentsInput): Mixing | null {
  const r = i.running;
  // The status names it running a moment before it is heard: bar 1 until then.
  if (!r || i.t >= r.end_s) return null;
  const d = r.detail;
  const bpb = i.details.get(r.from)?.beats_per_bar ?? 4;
  const of = d ? Math.max(1, Math.round(d.spec.length_beats / bpb)) : 1;
  const k = clamp01((i.t - r.start_s) / Math.max(1e-3, r.end_s - r.start_s));
  const gain = (deck: number) => {
    const lane = d?.decks[deck]?.lanes.find((l) => l.param === "gain");
    return clamp01(laneAt(lane?.points, i.t, deck === 0 ? 1 - k : k));
  };
  const a = gain(0);
  const b = gain(1);
  // A clip that plays only a song's vocal (EN-02), sounding now: whose voice over whose music.
  const sung = d?.decks.find((dv) => {
    if (dv.sources?.length !== 1 || dv.sources[0] !== "vocals") return false;
    const first = dv.warp[0]?.[0];
    const last = dv.warp[dv.warp.length - 1]?.[0];
    if (first === undefined || last === undefined || i.t < first || i.t > last) return false;
    return laneAt(dv.lanes.find((l) => l.param === "gain")?.points, i.t, 1) >= VOICE_MIN;
  });
  const voice = sung
    ? {
        voice: titleOf(i, sung.track),
        music: titleOf(i, sung.track === r.from ? r.to : r.from),
      }
    : null;
  return {
    voice,
    technique: nameOf(r),
    bar: Math.min(of, Math.floor(k * of) + 1),
    of,
    from: titleOf(i, r.from),
    to: titleOf(i, r.to),
    share: a + b > 0 ? b / (a + b) : k,
  };
}

/** The measured numbers in words: "level held", "level dipped 4.1 LU", "beats 4 ms". */
export function checksOf(m: MeasuredView | null): Chip["checks"] {
  if (!m) return [];
  const out: Chip["checks"] = [];
  const held = m.hole_lu <= HOLE_LU_MAX;
  out.push({
    text: held ? "level held" : `level dipped ${m.hole_lu.toFixed(1)} LU`,
    pass: held,
  });
  if (m.beat_median_ms !== null)
    out.push({
      text: `beats ${Math.round(m.beat_median_ms)} ms`,
      pass: m.beat_median_ms <= BEAT_MS_MAX,
    });
  return out;
}

function chipOf(i: MomentsInput): Chip | null {
  const l = i.last;
  if (!l || i.t < l.end_s || i.t >= l.end_s + CHIP_S) return null;
  if (i.running && i.t >= i.running.start_s) return null;
  return {
    id: l.id,
    template: l.template,
    label: nameOf(l),
    checks: checksOf(l.detail?.measured ?? null),
  };
}

/** The moments at heard time `i.t`. Pure: same input, same output. */
export function moments(i: MomentsInput): Moments {
  const mixing = mixingOf(i);
  let caption: Caption | null = null;
  if (mixing) {
    caption = {
      kind: "mixing",
      text: mixing.voice
        ? `Voice of ${mixing.voice.voice} · music of ${mixing.voice.music} · bar ${mixing.bar} of ${mixing.of}`
        : `Mixing · bar ${mixing.bar} of ${mixing.of}`,
    };
  } else if (i.skip && i.next && i.t < i.next.start_s) {
    const left = Math.max(0, Math.ceil(i.next.start_s - i.t));
    const mss = `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
    caption = {
      kind: "skip",
      text: `${i.skip.sooner ? "Skipping sooner" : "Skipping"} · ${nameOf(i.next)} into ${titleOf(i, i.next.to)} in ${mss}`,
    };
  } else if (i.next) {
    const w = whyWindow(i);
    const l = linkWindow(i);
    const link = linkText(i.next.link, i.keyCodes);
    if (w && i.t >= w[0] && i.t < w[1]) caption = { kind: "why", text: whyText(i, i.next) };
    else if (l && link && i.t >= l[0] && i.t < l[1]) caption = { kind: "link", text: link };
  }
  return { tiles: tilesOf(i), caption, mixing, chip: chipOf(i) };
}

/** A transition as the moments see it, from its detail alone (frozen frames, tests). */
export function fromDetail(d: TransitionDetailView): MomentTransition {
  return {
    id: d.id,
    recipe: d.recipe,
    start_s: d.start_s,
    end_s: d.end_s,
    outgoing_end_s: d.outgoing_end_s,
    template: d.template,
    from: d.from,
    to: d.to,
    link: d.spec.link ?? null,
    detail: d,
  };
}

/** A transition as the status names it, with its detail when it has been fetched. */
export function fromView(
  t: {
    id: string;
    recipe: string;
    start_s: number;
    end_s: number;
    outgoing_end_s: number;
    template: TemplateKind;
    from: { id: string };
    to: { id: string };
    link?: SongLink | null;
  } | null,
  detail: TransitionDetailView | null,
): MomentTransition | null {
  if (!t) return null;
  const known = detail && detail.id === t.id ? detail : null;
  return {
    id: t.id,
    recipe: t.recipe,
    start_s: t.start_s,
    end_s: t.end_s,
    outgoing_end_s: t.outgoing_end_s,
    template: t.template,
    from: t.from.id,
    to: t.to.id,
    link: t.link ?? known?.spec.link ?? null,
    detail: known,
  };
}
