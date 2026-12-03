// The set as a journey (SH-09, `docs/m10/4-show.md`): a thin strip above the song strip with
// the set so far and the planned songs ahead as segments whose height is each song's energy,
// a tick at each transition with its technique's family as a small glyph and its rating, and
// the position now. Pure: a description from the history, the running and planned transitions,
// the playing song and an energy lookup, with no drawing.
//
// A song is one step of the journey: every segment has the same width, so thirty songs stay
// legible, and the position inside the playing song's step is its share played.

import type { TemplateKind, TrackView, Verdict } from "../api/types.gen.ts";
import { technique } from "../display/words.ts";

/** A transition the journey shows: played (with its rating) or planned. */
export interface JourneyStep {
  id: string;
  from: TrackView;
  to: TrackView;
  template: TemplateKind;
  /** Output time it starts, s. */
  start_s: number;
  rating: { verdict: Verdict } | null;
}

export interface JourneyInput {
  /** Played transitions, in any order (the set log is newest first). */
  played: JourneyStep[];
  /** The transition in progress. */
  running: JourneyStep | null;
  /** The planned transitions, in order. */
  upcoming: JourneyStep[];
  /** The song playing, where it is and how long it is, s. */
  playing: { track: TrackView; position_s: number | null; duration_s: number | null } | null;
  /** A song's energy, 0 to 1, or null when unknown. */
  energy: (id: string) => number | null;
}

/** The technique families the strip draws as glyphs (TX-02 adds more; SH-10 draws them). */
export type Family = "blend" | "echo" | "filter" | "cut";

export const FAMILY_OF: Record<TemplateKind, Family> = {
  blend_bass_swap: "blend",
  quick_blend: "blend",
  tempo_ramp_blend: "blend",
  plain_crossfade: "blend",
  echo_out: "echo",
  filter_fade: "filter",
  cut_on_one: "cut",
};

export const FAMILY_WORDS: Record<Family, string> = {
  blend: "blend",
  echo: "echo out",
  filter: "filter",
  cut: "cut",
};

export type When = "played" | "now" | "ahead";

export interface Segment {
  track: TrackView;
  /** Left and right edges, 0 to 1 of the strip. */
  x0: number;
  x1: number;
  /** Energy 0 to 1; null when unknown (drawn as a hairline). */
  energy: number | null;
  when: When;
}

export interface Tick {
  id: string;
  /** Position, 0 to 1 of the strip. */
  x: number;
  family: Family;
  template: TemplateKind;
  rating: Verdict | null;
  when: When;
  /** What hovering it says. */
  label: string;
}

export interface Journey {
  segments: Segment[];
  ticks: Tick[];
  /** The position now, 0 to 1 of the strip; null with nothing playing. */
  position: number | null;
}

const name = (t: TrackView) => t.title ?? t.name;

export function tickLabel(s: JourneyStep, when: When): string {
  const rated =
    when === "ahead"
      ? "planned"
      : s.rating
        ? s.rating.verdict === "up"
          ? "rated good"
          : "rated bad"
        : when === "now"
          ? "mixing now"
          : "not rated";
  return `${name(s.from)} → ${name(s.to)} · ${technique(s.template)} · ${rated}`;
}

/** The journey's description. Pure. */
export function describeJourney(input: JourneyInput): Journey {
  const played = [...input.played].sort((a, b) => a.start_s - b.start_s);
  const steps: { step: JourneyStep; when: When }[] = played.map((step) => ({
    step,
    when: "played",
  }));
  const seen = new Set(steps.map((s) => s.step.id));
  if (input.running && !seen.has(input.running.id)) {
    steps.push({ step: input.running, when: "now" });
    seen.add(input.running.id);
  }
  for (const step of input.upcoming) {
    if (seen.has(step.id)) continue;
    steps.push({ step, when: "ahead" });
    seen.add(step.id);
  }
  // The songs, in order: the first transition's outgoing song, then each one's incoming song.
  const first = steps[0]?.step.from ?? input.playing?.track ?? null;
  if (!first) return { segments: [], ticks: [], position: null };
  const songs: TrackView[] = [first, ...steps.map((s) => s.step.to)];
  const n = songs.length;

  // The playing song's step: after the last played transition (or at the running one).
  const lastPlayed = steps.reduce((k, s, i) => (s.when === "played" ? i + 1 : k), 0);
  const playingId = input.playing?.track.id ?? null;
  let current = lastPlayed;
  if (playingId && songs[current]?.id !== playingId) {
    // The status may name the outgoing song while a mix runs: find it near the last played.
    const near = [current - 1, current + 1].find((k) => songs[k]?.id === playingId);
    if (near !== undefined) current = near;
  }
  const w = 1 / n;
  const segments: Segment[] = songs.map((track, k) => ({
    track,
    x0: k * w,
    x1: (k + 1) * w,
    energy: clampEnergy(input.energy(track.id)),
    when: k < current ? "played" : k === current ? "now" : "ahead",
  }));
  const ticks: Tick[] = steps.map(({ step, when }, k) => ({
    id: step.id,
    x: (k + 1) * w,
    family: FAMILY_OF[step.template] ?? "blend",
    template: step.template,
    rating: when === "ahead" ? null : (step.rating?.verdict ?? null),
    when,
    label: tickLabel(step, when),
  }));
  let position: number | null = null;
  if (input.playing) {
    const p = input.playing;
    const f =
      p.position_s !== null && p.duration_s !== null && p.duration_s > 0
        ? Math.max(0, Math.min(1, p.position_s / p.duration_s))
        : 0;
    position = (current + f) * w;
  }
  return { segments, ticks, position };
}

function clampEnergy(e: number | null): number | null {
  if (e === null || !Number.isFinite(e)) return null;
  return Math.max(0, Math.min(1, e));
}
