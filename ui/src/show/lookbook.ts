// The show's fixture sets (SH-02, SH-03): scene inputs built from the recorded fixture songs
// (`src/test/fixtures/visuals.json`, synthetic tracks from `dj-fixtures`), for unit tests, the
// mock-ups and the look book. The recording has echo-outs only, so a beat-matched bass-swap
// blend and a cut on the one are made here from the recorded songs, their beats and a
// recorded transition's shape. Kit builds and tests only.

import type { DeckView, TemplateKind, TrackView, TransitionDetailView } from "../api/types.gen.ts";
import type { Visuals } from "../display/model.ts";
import { fromBase64, recordedVisuals } from "../test/recording.ts";
import { parseWaveform } from "../waveform/data.ts";
import type { JourneyStep } from "./journey.ts";
import { fromDetail, type Moments, moments } from "./moments.ts";
import type { SceneInput } from "./scene.ts";

/** The recorded songs, by the start of their ids (`dj-fixtures` names). */
export const SONGS = {
  /** house_124_am: 124 BPM, 171 s; intro, full, full, quiet, full, outro. */
  house: "0791f99d",
  /** house_48k_124: 124 BPM, 140 s. */
  house48: "34a73be3",
  /** hiphop_85, analysed at 170 BPM, 68 s. */
  hiphop: "9538d2df",
} as const;

export function fixtureVisuals(): Visuals {
  const v: Visuals = { details: new Map(), waveforms: new Map() };
  for (const [id, t] of Object.entries(recordedVisuals.tracks)) {
    v.details.set(id, t.detail);
    const w = t.waveform ? parseWaveform(fromBase64(t.waveform)) : null;
    if (w) v.waveforms.set(id, w);
  }
  return v;
}

/** The full id of a recorded song whose id starts with `prefix`. */
export function songId(v: Visuals, prefix: string): string {
  const id = [...v.details.keys()].find((k) => k.startsWith(prefix));
  if (!id) throw new Error(`no recorded song ${prefix}`);
  return id;
}

const base = (): TransitionDetailView => {
  const t = Object.values(recordedVisuals.transitions.planned)[0];
  if (!t) throw new Error("no recorded transition");
  return structuredClone(t);
};

function barTime(v: Visuals, id: string, bar: number): number {
  const b = v.details.get(id)?.bars.find((x) => x.bar === bar);
  if (!b) throw new Error(`no bar ${bar}`);
  return b.time_s;
}

/**
 * A transition out of `house` at its bar `fromBar` (it plays from output 0 at its own speed)
 * into `into` at its bar 1. `matched`: the incoming beats are warped onto the outgoing ones;
 * otherwise the incoming song plays at its own speed from the start.
 */
export function makeTransition(
  v: Visuals,
  opts: {
    template: TemplateKind;
    into: string;
    fromBar: number;
    bars: number;
    matched: boolean;
    id?: string;
  },
): TransitionDetailView {
  const out = songId(v, SONGS.house);
  const into = songId(v, opts.into);
  const od = v.details.get(out);
  const id = v.details.get(into);
  if (!od || !id) throw new Error("missing fixture detail");
  const start = barTime(v, out, opts.fromBar);
  const beats = opts.bars * 4;
  const cut = opts.template === "cut_on_one";
  const echo = opts.template === "echo_out";
  const end = cut ? start : barTime(v, out, opts.fromBar + opts.bars);
  const pivot = cut ? start : barTime(v, out, opts.fromBar + Math.floor(opts.bars / 2));
  const entry = barTime(v, into, 1);
  const i0 = od.beats.findIndex((b) => Math.abs(b - start) < 0.002);
  const j0 = id.beats.findIndex((b) => Math.abs(b - entry) < 0.002);
  const warp: Array<[number, number]> = [];
  if (opts.matched && !cut) {
    for (let k = 0; k <= beats; k++) {
      const u = od.beats[i0 + k];
      const s = id.beats[j0 + k];
      if (u === undefined || s === undefined) break;
      warp.push([u, s]);
    }
  } else warp.push([start, entry]);
  const last = warp[warp.length - 1] ?? [start, entry];
  const songEnd = id.track.duration_s ?? 60;
  warp.push([last[0] + (songEnd - last[1]), songEnd]);
  // An echo-out: the send rises over the bar before the pivot, the dry signal stops there and
  // the echo carries on; the incoming song comes in at the pivot.
  const outLanes: DeckView["lanes"] = echo
    ? [
        {
          param: "gain",
          points: [
            [pivot - 0.01, 1],
            [pivot, 0],
          ],
        },
        {
          param: "echo_send",
          points: [
            [barTime(v, out, opts.fromBar + Math.floor(opts.bars / 2) - 1), 0],
            [pivot, 0.8],
            [end, 0.8],
          ],
        },
        { param: "echo_feedback", points: [[start, 0.55]] },
      ]
    : cut
      ? [
          {
            param: "gain",
            points: [
              [start - 0.01, 1],
              [start, 0],
            ],
          },
        ]
      : [
          {
            param: "gain",
            points: [
              [start, 1],
              [pivot, 0.9],
              [end, 0],
            ],
          },
          {
            param: "eq_low",
            points: [
              [pivot - 0.02, 1],
              [pivot, 0],
            ],
          },
        ];
  const inLanes: DeckView["lanes"] = echo
    ? [
        {
          param: "gain",
          points: [
            [pivot - 0.01, 0],
            [pivot, 1],
          ],
        },
      ]
    : cut
      ? [
          {
            param: "gain",
            points: [
              [start - 0.01, 0],
              [start, 1],
            ],
          },
        ]
      : [
          {
            param: "gain",
            points: [
              [start, 0],
              [pivot, 0.9],
              [end, 1],
            ],
          },
          {
            param: "eq_low",
            points: [
              [pivot - 0.02, 0],
              [pivot, 1],
            ],
          },
        ];
  const t = base();
  const bpm = (d: typeof od) => {
    const n = d.beats.length;
    return n > 1 ? (60 * (n - 1)) / ((d.beats[n - 1] ?? 0) - (d.beats[0] ?? 0)) : null;
  };
  t.id = opts.id ?? `lookbook:${opts.template}`;
  t.recipe = `${opts.template}-${opts.matched ? "matched" : "native"}`;
  t.template = opts.template;
  t.cause = "planned";
  t.from = out;
  t.to = into;
  t.start_s = cut ? start - 0.01 : start;
  t.pivot_s = pivot;
  t.outgoing_end_s = end;
  t.end_s = cut ? start : end;
  t.spec = {
    ...t.spec,
    template: opts.template,
    express: false,
    outgoing: out,
    incoming: into,
    outgoing_bar: opts.fromBar,
    outgoing_s: start,
    incoming_bar: 1,
    incoming_s: entry,
    length_beats: cut ? 0 : beats,
    length_s: end - start,
  };
  t.decks = [
    {
      track: out,
      lanes: outLanes,
      native_bpm: bpm(od),
      played_bpm: bpm(od),
      pitch_semitones: 0,
      trim_db: 0,
      warp: [
        [0, 0],
        [end + 0.01, end + 0.01],
      ],
    },
    {
      track: into,
      lanes: inLanes,
      native_bpm: bpm(id),
      played_bpm: opts.matched ? bpm(od) : bpm(id),
      pitch_semitones: 0,
      trim_db: 0,
      warp,
    },
  ];
  return t;
}

/** The look book's timelines: a 16-bar bass-swap blend, a cut on the one, a 4-bar echo-out. */
export type Story = "blend" | "cut" | "echo";

export interface StoryOpts {
  /** Into the 170 BPM song at its own speed: a blend that is not beat-matched. */
  unmatched?: boolean;
  /** Output meter and 3 s level, LUFS. */
  meterLufs?: number | null;
  levelLufs?: number | null;
  reduceMotion?: boolean;
  /** The transition is a pending skip (the gate in the warning colour). */
  skipping?: boolean;
}

/** The transition a fixture story turns on. */
export function storyTransition(v: Visuals, story: Story, o: StoryOpts = {}): TransitionDetailView {
  if (story === "echo")
    return makeTransition(v, {
      template: "echo_out",
      into: SONGS.house48,
      fromBar: 73,
      bars: 4,
      matched: false,
    });
  return story === "blend"
    ? makeTransition(v, {
        template: "blend_bass_swap",
        into: o.unmatched ? SONGS.hiphop : SONGS.house48,
        fromBar: 73,
        bars: 16,
        matched: !o.unmatched,
      })
    : makeTransition(v, {
        template: "cut_on_one",
        into: SONGS.hiphop,
        fromBar: 57,
        bars: 0,
        matched: false,
      });
}

/** A fixture story as a function of output time (the transition is made once). */
export function storyAt(v: Visuals, story: Story, o: StoryOpts = {}): (t: number) => SceneInput {
  const tr = storyTransition(v, story, o);
  const house = songId(v, SONGS.house);
  const next = { id: tr.id, skipping: o.skipping ?? false };
  const playing = { track: house, position: 0, rate: 1, at: 0 };
  const transitions = [tr];
  return (t) => ({
    t,
    visuals: v,
    playing: t < tr.start_s ? playing : null,
    transitions,
    next: t < tr.end_s ? next : null,
    meterLufs: o.meterLufs === undefined ? -12 : o.meterLufs,
    levelLufs: o.levelLufs === undefined ? -13 : o.levelLufs,
    reduceMotion: o.reduceMotion ?? false,
  });
}

/** Everything the show needs at output time `t` of a fixture story. */
export function storyInput(v: Visuals, story: Story, t: number, o: StoryOpts = {}): SceneInput {
  return storyAt(v, story, o)(t);
}

/** The look book's frames: a name, a story and an output time (SH-03). */
export function lookbook(v: Visuals): { name: string; story: Story; at: number }[] {
  const blend = storyTransition(v, "blend");
  const cut = storyTransition(v, "cut");
  const span = blend.end_s - blend.start_s;
  return [
    { name: "quiet-intro", story: "blend", at: 6 },
    { name: "loud-hook", story: "blend", at: 72 },
    { name: "drop", story: "blend", at: barTime(v, songId(v, SONGS.house), 57) },
    { name: "before-gate", story: "blend", at: blend.start_s - 10 },
    { name: "blend-25", story: "blend", at: blend.start_s + span * 0.25 },
    { name: "blend-50", story: "blend", at: blend.start_s + span * 0.5 },
    { name: "blend-75", story: "blend", at: blend.start_s + span * 0.75 },
    { name: "moment", story: "cut", at: cut.pivot_s + 0.05 },
  ];
}

/** Output time of a bar's first beat in the blend story while the first song plays alone. */
export function onTheBar(v: Visuals, bar = 38): number {
  return barTime(v, songId(v, SONGS.house), bar);
}

/** Five points through each story's transition (SH-05): its start, a quarter, half, three
 * quarters and its end; around the pivot for the cut. */
export function mixFrames(v: Visuals): { name: string; story: Story; at: number }[] {
  const out: { name: string; story: Story; at: number }[] = [];
  for (const story of ["blend", "echo"] as const) {
    const tr = storyTransition(v, story);
    const span = tr.end_s - tr.start_s;
    for (const k of [0, 0.25, 0.5, 0.75, 1])
      out.push({ name: `${story}-${Math.round(k * 100)}`, story, at: tr.start_s + span * k });
  }
  const cut = storyTransition(v, "cut");
  for (const [k, dt] of [
    ["before-1s", -1],
    ["before-quarter", -0.25],
    ["on", 0.05],
    ["after-quarter", 0.25],
    ["after-1s", 1],
  ] as const)
    out.push({ name: `cut-${k}`, story: "cut", at: cut.pivot_s + dt });
  return out;
}

/** A measured result for the result chip's frames (made up, inside the gates). */
export const MEASURED_OK = {
  beat_median_ms: 4,
  failures: [],
  hole_lu: 1.2,
  jump_db: 0.4,
  mix_lufs: [],
  mix_start_s: 0,
  passed: true,
};

/** The moments of a fixture story at output time `t` (SH-05). */
export function storyMoments(
  v: Visuals,
  story: Story,
  o: StoryOpts & {
    /** Output time the choice was made (or last changed); 40 s before the start if left out. */
    since?: number;
    cause?: TransitionDetailView["cause"];
    /** Rank of the chosen song by step cost (0: the cheapest). */
    rank?: number;
  } = {},
): (t: number) => Moments {
  const tr = storyTransition(v, story, o);
  if (o.cause) tr.cause = o.cause;
  if (o.rank !== undefined) tr.chosen_rank = o.rank;
  const done = { ...tr, measured: MEASURED_OK };
  const since = o.since ?? tr.start_s - 40;
  return (t) =>
    moments({
      t,
      next: t < tr.start_s ? fromDetail(tr) : null,
      skip: o.skipping ? { sooner: false } : null,
      running: t >= tr.start_s && t < tr.end_s ? fromDetail(tr) : null,
      last: t >= tr.end_s ? fromDetail(done) : null,
      recipeSince: t < tr.start_s ? since : null,
      details: v.details,
    });
}

/**
 * A set of `n` songs as `n - 1` transitions (SH-09's frozen frames and tests): the recorded
 * fixture songs in turn, each step a fictional song number so thirty can be told apart, the
 * techniques in turn, some rated good, some bad, some not.
 */
export function manySongs(n: number): JourneyStep[] {
  const names = ["house_124_am", "drift_linear_122_126", "house_48k_124", "hiphop_85"];
  const templates: TemplateKind[] = [
    "blend_bass_swap",
    "echo_out",
    "cut_on_one",
    "filter_fade",
    "quick_blend",
    "tempo_ramp_blend",
  ];
  const song = (k: number): TrackView => {
    const base = names[k % names.length] ?? "song";
    return { id: `song-${k}`, name: `${base} (${k + 1})`, title: null, artist: null };
  };
  const out: JourneyStep[] = [];
  for (let k = 0; k + 1 < n; k++) {
    const r = k % 5;
    out.push({
      id: `set:${k + 1}`,
      from: song(k),
      to: song(k + 1),
      template: templates[k % templates.length] ?? "echo_out",
      start_s: 150 * (k + 1),
      rating: r === 0 ? { verdict: "up" } : r === 2 ? { verdict: "down" } : null,
    });
  }
  return out;
}

/** An energy arc for `manySongs`: waves of four songs rising, then a step down. */
export function manyEnergy(id: string): number | null {
  const k = Number(id.replace(/^song-/, ""));
  if (!Number.isFinite(k)) return null;
  if (k % 11 === 7) return null;
  return 0.35 + 0.15 * (k % 4) + 0.1 * Math.sin(k / 5);
}
