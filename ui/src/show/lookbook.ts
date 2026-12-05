// The show's fixture sets (SH-02, SH-03): scene inputs built from the recorded fixture songs
// (`src/test/fixtures/visuals.json`, synthetic tracks from `dj-fixtures`), for unit tests, the
// mock-ups and the look book. The recording has echo-outs only, so a beat-matched bass-swap
// blend and a cut on the one are made here from the recorded songs, their beats and a
// recorded transition's shape. SH-10 adds a song recorded with its stems (`songs.json`: its
// events, labels and vocal lines) and a loop made the same way. Kit builds and tests only.

import type { DeckView, SongLink, TemplateKind, TransitionDetailView } from "../api/types.gen.ts";
import type { Visuals } from "../display/model.ts";
import { withStems } from "../host/visuals.tsx";
import { fromBase64, recordedSongs, recordedVisuals } from "../test/recording.ts";
import { parseWaveform } from "../waveform/data.ts";
import { fromDetail, linkText, type Moments, moments, WHY_LEAD_S } from "./moments.ts";
import type { SceneInput } from "./scene.ts";

/** The recorded songs, by the start of their ids (`dj-fixtures` names). */
export const SONGS = {
  /** house_124_am: 124 BPM, 171 s; intro, full, full, quiet, full, outro. */
  house: "0791f99d",
  /** house_48k_124: 124 BPM, 140 s. */
  house48: "34a73be3",
  /** hiphop_85, analysed at 170 BPM, 68 s. */
  hiphop: "9538d2df",
  /** edm_drop_128 with its stems (`songs.json`): breakdown with a sung hook at bar 16, build
   * at 24, drop at 32 (60 s), breakdown at 48, drop at 56; six vocal lines. */
  edm: "eac2bb55",
  /** pop_hook_first_118 with its stems (`songs.json`): its hook (bars 1, 17 and 33) and
   * verses between, ten vocal lines. */
  pop: "ec097075",
} as const;

export function fixtureVisuals(): Visuals {
  const v: Visuals = { details: new Map(), waveforms: new Map() };
  for (const [id, t] of Object.entries(recordedVisuals.tracks)) {
    v.details.set(id, t.detail);
    const w = t.waveform ? parseWaveform(fromBase64(t.waveform)) : null;
    if (w) v.waveforms.set(id, w);
  }
  // The song with stems: its waveform carries the four stem lanes as the console adds them.
  for (const [id, t] of Object.entries(recordedSongs.tracks)) {
    v.details.set(id, t.detail);
    const w = parseWaveform(fromBase64(t.waveform));
    if (w) v.waveforms.set(id, withStems(w, parseWaveform(fromBase64(t.stems))));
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
    /** The incoming song's bar it enters at (1 when left out). */
    entryBar?: number;
    /** The outgoing song loops (EN-01): the `bars` before `atBar` play `passes` times, the
     * first repeat starting where `atBar` would have. */
    loop?: { atBar: number; bars: number; passes: number };
    /** The incoming song's vocal stem rises with its fader (a song with stems, SH-10). */
    stemVocals?: boolean;
    /** The outgoing song (house_124_am when left out). */
    from?: string;
  },
): TransitionDetailView {
  const out = songId(v, opts.from ?? SONGS.house);
  const into = songId(v, opts.into);
  const od = v.details.get(out);
  const id = v.details.get(into);
  if (!od || !id) throw new Error("missing fixture detail");
  const start = barTime(v, out, opts.fromBar);
  const beats = opts.bars * 4;
  // A cut, or a moment that lands on the one with no overlap (a reset, a wash: TX-09).
  const cut = opts.template === "cut_on_one" || opts.bars === 0;
  const echo = opts.template === "echo_out";
  const end = cut ? start : barTime(v, out, opts.fromBar + opts.bars);
  const pivot = cut ? start : barTime(v, out, opts.fromBar + Math.floor(opts.bars / 2));
  const entry = barTime(v, into, opts.entryBar ?? 1);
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
          ...(opts.stemVocals
            ? [
                {
                  param: "stem_vocals",
                  points: [
                    [start, 0],
                    [pivot, 1],
                  ] as Array<[number, number]>,
                },
              ]
            : []),
        ];
  // The outgoing song's warp: steady, or with a loop's jumps (two points at one output time).
  const outWarp: Array<[number, number]> = [[0, 0]];
  let lag = 0;
  if (opts.loop) {
    const a = barTime(v, out, opts.loop.atBar);
    const len = a - barTime(v, out, opts.loop.atBar - opts.loop.bars);
    for (let k = 0; k < opts.loop.passes - 1; k++) {
      outWarp.push([a + k * len, a], [a + k * len, a - len]);
    }
    lag = (opts.loop.passes - 1) * len;
    outWarp.push([a + lag, a]);
  }
  outWarp.push([end + 0.01, end + 0.01 - lag]);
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
  // The recorded plan's shortlist with the story's song in the chosen place: the recorded
  // plan may have chosen another song, which takes the story song's place, so the costs, the
  // ranks and the choice keep the recorded plan's shape.
  const picked = t.shortlist.find((c) => c.chosen)?.track;
  if (picked && picked !== into)
    t.shortlist = t.shortlist.map((c) =>
      c.track === picked ? { ...c, track: into } : c.track === into ? { ...c, track: picked } : c,
    );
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
    incoming_bar: opts.entryBar ?? 1,
    incoming_s: entry,
    length_beats: cut ? 0 : beats,
    length_s: end - start,
  };
  t.decks = [
    {
      track: out,
      role: "outgoing",
      sources: null,
      lanes: outLanes,
      native_bpm: bpm(od),
      played_bpm: bpm(od),
      pitch_semitones: 0,
      trim_db: 0,
      warp: outWarp,
    },
    {
      track: into,
      role: "incoming",
      sources: null,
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

/** The look book's timelines: a 16-bar bass-swap blend, a cut on the one, a 4-bar echo-out;
 * and for SH-10 the blend into the song with stems (entering on its sung breakdown), the blend
 * with the outgoing song playing its bar 77 four times before the pivot, and the song with
 * stems alone; for SH-11 the recorded roll into a drop, as the engine planned and played it. */
export type Story =
  | "blend"
  | "cut"
  | "echo"
  | "stems"
  | "loop"
  | "edm"
  | "pop"
  | "tease"
  | "mashup"
  | "brake"
  | "wash"
  | "roll";

/** The stories a URL may ask for. */
export const STORIES: Story[] = [
  "blend",
  "cut",
  "echo",
  "stems",
  "loop",
  "edm",
  "pop",
  "tease",
  "mashup",
  "brake",
  "wash",
  "roll",
];

/** `beats` beats of song `inId` from its bar `inBar`, warped onto song `outId`'s beats from its
 * bar `outBar` (beat-matched): a clip's warp. */
function beatWarp(
  v: Visuals,
  outId: string,
  outBar: number,
  inId: string,
  inBar: number,
  beats: number,
): Array<[number, number]> {
  const od = v.details.get(outId);
  const id = v.details.get(inId);
  if (!od || !id) throw new Error("missing fixture detail");
  const i0 = od.beats.findIndex((b) => Math.abs(b - barTime(v, outId, outBar)) < 0.002);
  const j0 = id.beats.findIndex((b) => Math.abs(b - barTime(v, inId, inBar)) < 0.002);
  const out: Array<[number, number]> = [];
  for (let k = 0; k <= beats; k++) {
    const u = od.beats[i0 + k];
    const s = id.beats[j0 + k];
    if (u === undefined || s === undefined) break;
    out.push([u, s]);
  }
  return out;
}

/** Gain in over `rise` s from `a`, held, out over `fall` s to `b`. */
const envelope = (a: number, b: number, level: number, rise: number, fall: number) => ({
  param: "gain",
  points: [
    [a, 0],
    [a + rise, level],
    [b - fall, level],
    [b, 0],
  ] as Array<[number, number]>,
});

/**
 * A tease and recall (TX-08's shape, EN-02's clip; SH-10): four bars of the hook song's second
 * hook (bars 17 to 21), without its vocal, beat-matched under house_124_am at its bars 53 to
 * 57; then the real blend at bar 73 enters the song on that hook.
 */
function makeTease(v: Visuals): TransitionDetailView {
  const house = songId(v, SONGS.house);
  const pop = songId(v, SONGS.pop);
  const t = makeTransition(v, {
    template: "tease_recall",
    into: SONGS.pop,
    fromBar: 73,
    bars: 16,
    matched: true,
    entryBar: 17,
    id: "lookbook:tease",
  });
  // As TX-08 plans it: four hook bars from bar 17 without the vocal, 16 bars before the entry.
  t.spec.params = {
    ...t.spec.params,
    echo: null,
    tease: { bars: 4, gap_bars: 16, hook_bar: 17, vocal: false },
  };
  const warp = beatWarp(v, house, 53, pop, 17, 16);
  const a = warp[0]?.[0] ?? 0;
  const b = warp[warp.length - 1]?.[0] ?? 0;
  const bar = (b - a) / 4;
  const first = t.decks[1];
  t.decks.push({
    track: pop,
    role: "tease",
    sources: ["drums", "bass", "other"],
    lanes: [envelope(a, b, 0.6, bar / 4, bar)],
    native_bpm: first?.native_bpm ?? null,
    played_bpm: first?.played_bpm ?? null,
    pitch_semitones: 0,
    trim_db: 0,
    warp,
  });
  return t;
}

/**
 * A mashup passage (TX-07's shape, EN-02's clips; SH-10): from edm_drop_128's second drop (bar
 * 56) the hook song's vocal alone (its bars 17 to 25, beat-matched) sings for eight bars over
 * it, edm's own vocal stem closed; at bar 64 the hook song comes in whole from its bar 25 and
 * edm leaves over eight bars, the bass swapping at once.
 */
function makeMashup(v: Visuals): TransitionDetailView {
  const edm = songId(v, SONGS.edm);
  const pop = songId(v, SONGS.pop);
  const t = makeTransition(v, {
    template: "mashup_passage",
    from: SONGS.edm,
    into: SONGS.pop,
    fromBar: 64,
    bars: 8,
    matched: true,
    entryBar: 25,
    id: "lookbook:mashup",
  });
  // As TX-07 plans it: the incoming song's vocal over the outgoing song's music, 8 bars.
  t.spec.params = {
    ...t.spec.params,
    echo: null,
    acapella: "incoming",
    mashup: { bars: 8, score: 0.8 },
  };
  const a = barTime(v, edm, 56);
  const pivot = barTime(v, edm, 64);
  const end = barTime(v, edm, 72);
  const [out, inc] = t.decks;
  if (!out || !inc) throw new Error("no decks");
  out.lanes = [
    {
      param: "gain",
      points: [
        [a, 1],
        [pivot, 1],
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
    {
      param: "stem_vocals",
      points: [
        [a - 0.02, 1],
        [a, 0],
      ],
    },
  ];
  inc.lanes = [
    {
      param: "gain",
      points: [
        [pivot - 0.02, 0],
        [pivot, 1],
      ],
    },
  ];
  const warp = beatWarp(v, edm, 56, pop, 17, 32);
  t.decks.push({
    track: pop,
    role: "acapella",
    sources: ["vocals"],
    lanes: [envelope(a, pivot, 1, 0.02, 0.02)],
    native_bpm: inc.native_bpm,
    played_bpm: inc.played_bpm,
    pitch_semitones: 0,
    trim_db: 0,
    warp,
  });
  t.start_s = a;
  t.pivot_s = pivot;
  t.outgoing_end_s = end;
  t.end_s = end;
  t.spec = { ...t.spec, outgoing_bar: 56, outgoing_s: a, length_beats: 64, length_s: end - a };
  return t;
}

/** The stories of one song alone, with no transition. */
export const SOLO: Partial<Record<Story, keyof typeof SONGS>> = { edm: "edm", pop: "pop" };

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
  if (story === "roll") return auditionedTransition();
  if (story === "tease") return makeTease(v);
  if (story === "mashup") return makeMashup(v);
  if (story === "brake" || story === "wash") return makeEffect(v, story);
  if (story === "stems")
    return makeTransition(v, {
      template: "blend_bass_swap",
      into: SONGS.edm,
      fromBar: 73,
      bars: 16,
      matched: true,
      entryBar: 16,
      stemVocals: true,
    });
  if (story === "loop")
    return makeTransition(v, {
      template: "blend_bass_swap",
      into: SONGS.house48,
      fromBar: 73,
      bars: 16,
      matched: true,
      loop: { atBar: 78, bars: 1, passes: 4 },
    });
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
  const meter = {
    meterLufs: o.meterLufs === undefined ? -12 : o.meterLufs,
    levelLufs: o.levelLufs === undefined ? -13 : o.levelLufs,
    reduceMotion: o.reduceMotion ?? false,
  };
  const solo = SOLO[story];
  if (solo) {
    // A song with stems alone, from its start.
    const playing = { track: songId(v, SONGS[solo]), position: 0, rate: 1, at: 0 };
    return (t) => ({ t, visuals: v, playing, transitions: [], next: null, ...meter });
  }
  const tr = storyTransition(v, story, o);
  const next = { id: tr.id, skipping: o.skipping ?? false };
  // As the live console bounds it: the steady play ends where the transition starts. The made
  // stories start their first song at output 0; a recorded one plays it from its deck's first
  // warp point.
  const w0 = story === "roll" ? tr.decks[0]?.warp[0] : undefined;
  const position = w0 ? w0[1] - w0[0] : 0;
  const playing = { track: tr.from, position, rate: 1, at: 0, until: tr.start_s };
  const transitions = [tr];
  return (t) => ({
    t,
    visuals: v,
    playing: t < tr.start_s ? playing : null,
    transitions,
    next: t < tr.end_s ? next : null,
    ...meter,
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

/** The look book's SH-10 frames: the song with stems alone (its build, drop and sung lines
 * ahead), the blend into it, and the loop. */
export function engineFrames(v: Visuals): { name: string; story: Story; at: number }[] {
  const stems = storyTransition(v, "stems");
  const span = stems.end_s - stems.start_s;
  const house = songId(v, SONGS.house);
  const loopAt = barTime(v, house, 78);
  const bar = loopAt - barTime(v, house, 77);
  return [
    // edm_drop_128: the sung breakdown from 29.5 s, the build from 45 s, the drop at 60 s.
    { name: "edm-sung", story: "edm", at: 33 },
    { name: "edm-build-ahead", story: "edm", at: 41 },
    { name: "edm-drop-ahead", story: "edm", at: 50 },
    // pop_hook_first_118: a verse from 16.3 s, the hook again from 32.5 s.
    { name: "pop-hook-ahead", story: "pop", at: 27 },
    { name: "stems-25", story: "stems", at: stems.start_s + span * 0.25 },
    { name: "stems-50", story: "stems", at: stems.start_s + span * 0.5 },
    { name: "stems-100", story: "stems", at: stems.end_s + 2 },
    { name: "loop-ahead", story: "loop", at: loopAt - 6 },
    { name: "loop-pass-2", story: "loop", at: loopAt + bar * 0.5 },
    { name: "loop-pass-4", story: "loop", at: loopAt + bar * 2.5 },
    ...clipFrames(v),
  ];
}

/**
 * EN-03's effects on the cut into the 170 BPM song (SH-10): `brake`, house_124_am slows to a
 * stop over the two beats before the cut (its varispeed falls from 1 to 0); `wash`, its reverb
 * send rises over the two bars before the cut, so it dissolves into the reverb as it stops.
 */
function makeEffect(v: Visuals, kind: "brake" | "wash"): TransitionDetailView {
  const t = makeTransition(v, {
    template: kind === "brake" ? "reset" : "reverb_wash",
    into: SONGS.hiphop,
    fromBar: 57,
    bars: 0,
    matched: false,
    id: `lookbook:${kind}`,
  });
  // As TX-09 plans them: a brake over two beats; a wash over two bars.
  t.spec.params = {
    ...t.spec.params,
    echo: null,
    moment: { beats: kind === "brake" ? 2 : 8, gap_beats: 0, riser: false, spin_back: false },
  };
  const house = songId(v, SONGS.house);
  const cut = t.pivot_s;
  const out = t.decks[0];
  if (!out) throw new Error("no outgoing deck");
  if (kind === "brake") {
    const beat = (cut - barTime(v, house, 56)) / 4;
    out.lanes.push({
      param: "varispeed",
      points: [
        [cut - 2 * beat, 1],
        [cut, 0],
      ],
    });
  } else {
    out.lanes.push({
      param: "reverb_send",
      points: [
        [barTime(v, house, 55), 0],
        [cut, 1],
      ],
    });
  }
  // The transition starts where its effect does.
  const from = out.lanes.at(-1)?.points[0]?.[0] ?? t.start_s;
  t.start_s = from;
  t.spec = { ...t.spec, outgoing_s: from, length_s: cut - from };
  return t;
}

/** SH-10's second half: a tease ahead, under the song and gone; a mashup ahead, in its
 * passage and after it; a brake and a reverb wash ahead and as they happen. */
export function clipFrames(v: Visuals): { name: string; story: Story; at: number }[] {
  const tease = storyTransition(v, "tease").decks[2]?.warp ?? [];
  const a = tease[0]?.[0] ?? 0;
  const b = tease[tease.length - 1]?.[0] ?? 0;
  const mash = storyTransition(v, "mashup");
  const bar = (mash.pivot_s - mash.start_s) / 8;
  const cut = storyTransition(v, "brake").pivot_s;
  return [
    { name: "tease-ahead", story: "tease", at: a - 6 },
    { name: "tease-in", story: "tease", at: a + (b - a) / 2 },
    { name: "tease-gone", story: "tease", at: b + 4 },
    { name: "mashup-ahead", story: "mashup", at: mash.start_s - 5 },
    { name: "mashup-passage", story: "mashup", at: mash.start_s + bar * 4.5 },
    { name: "mashup-after", story: "mashup", at: mash.pivot_s + bar * 3.5 },
    { name: "brake-ahead", story: "brake", at: cut - 3 },
    { name: "brake-in", story: "brake", at: cut - 0.4 },
    { name: "wash-ahead", story: "wash", at: cut - 6 },
    { name: "wash-in", story: "wash", at: cut - 1 },
  ];
}

/**
 * Techniques in words (SH-10, third part): the console over each story with a technique's
 * parameters, where its words show: the why caption before the gate (`why-*`, 17 s before the
 * transition, inside the caption's window), the mix panel and the mixing caption while it runs
 * (`mix-*`).
 */
export function wordFrames(v: Visuals): { name: string; story: Story; at: number }[] {
  const out: { name: string; story: Story; at: number }[] = [];
  for (const story of ["echo", "tease", "mashup", "wash", "brake"] as const) {
    const tr = storyTransition(v, story);
    out.push({ name: `why-${story}`, story, at: tr.start_s - 17 });
    const mid = tr.end_s > tr.start_s ? (tr.start_s + tr.end_s) / 2 : tr.start_s - 3;
    out.push({ name: `mix-${story}`, story, at: mid });
  }
  return out;
}

/**
 * The proof of the show (SH-11): the console's words over a mashup passage, a tease, and the
 * recorded roll into a drop (ahead, its second repeat, the drop, after), at a frame each.
 */
export function proofFrames(v: Visuals): { name: string; story: Story; at: number }[] {
  const roll = storyTransition(v, "roll");
  const bar = 4 * (60 / (roll.decks[0]?.played_bpm ?? 120));
  const clips = clipFrames(v).filter((f) =>
    ["mashup-passage", "tease-ahead", "tease-in"].includes(f.name),
  );
  return [
    ...clips,
    { name: "roll-ahead", story: "roll", at: roll.start_s - 6 },
    // In its second repeat: two beats, one, a half, a half (the recorded warp).
    { name: "roll-in", story: "roll", at: roll.start_s + bar * 0.6 },
    { name: "roll-drop", story: "roll", at: roll.pivot_s + 0.05 },
    { name: "roll-after", story: "roll", at: roll.pivot_s + 4 },
  ];
}

/**
 * Every state of the show on frozen data (SH-11), for the mock-ups route (`#/mock`): a name
 * and the query `#/mock/show` takes. The look book's moments, five points through each mix,
 * the engine's parts, the clips and effects, the roll, the techniques in words, each with the
 * console's words over it; a pending skip, Reduce Motion, an unmatched blend, long titles;
 * the still states; the three sheets; the inspector four ways.
 */
export function showStates(v: Visuals): { name: string; query: string }[] {
  const out: { name: string; query: string }[] = [];
  const add = (name: string, query: string) => {
    if (!out.some((x) => x.name === name)) out.push({ name, query });
  };
  const words = "hold=1&hud=1&console=1&moments=1";
  const at = (t: number) => Number(t.toFixed(3));
  for (const f of [
    ...lookbook(v),
    ...mixFrames(v),
    ...engineFrames(v),
    ...clipFrames(v),
    ...proofFrames(v),
    ...wordFrames(v),
  ])
    add(f.name, `story=${f.story}&at=${at(f.at)}&${words}`);
  for (const f of linkFrames(v))
    add(f.name, `story=${f.story}&at=${at(f.at)}&${words}&link=${f.link}`);
  const blend = storyTransition(v, "blend");
  add("skip-pending", `story=blend&at=${at(blend.start_s - 10)}&${words}&skip=1`);
  add("reduce-motion", `story=blend&at=72&${words}&reduce=1`);
  add(
    "unmatched-50",
    `story=blend&at=${at((blend.start_s + blend.end_s) / 2)}&${words}&unmatched=1`,
  );
  add("long-titles", `story=blend&at=72&${words}&tags=1`);
  for (const state of ["empty", "analysing", "ready", "failed", "stopped", "lost"])
    add(`still-${state}`, `story=blend&at=72&hold=1&state=${state}`);
  for (const sheet of ["library", "log", "health"])
    add(`sheet-${sheet}`, `story=blend&at=72&hold=1&sheet=${sheet}`);
  add("inspect-next", "story=blend&at=60&hold=1&moments=1&inspect=next");
  add("inspect-played", "story=echo&at=150&hold=1&moments=1&inspect=played");
  add(
    "inspect-auditioned",
    `story=roll&at=${at(storyTransition(v, "roll").pivot_s + 4)}&hold=1&moments=1&inspect=auditioned`,
  );
  add("inspect-repaired", "story=blend&at=60&hold=1&moments=1&inspect=repaired");
  return out;
}

/**
 * TX-11's links, made by hand (SH-10's link caption): the recorded set has none (its fixture
 * songs carry no tags). Invented words only, never a real library's: one of each kind, and a
 * title word link with its five words.
 */
export const LINK_MOCKS = {
  title_word: { kind: "title_word", words: ["night"] },
  double: { kind: "double", words: ["Northern Lamps"] },
  era: { kind: "era", words: ["1980s"] },
  lift: { kind: "lift", words: ["+2", "1m", "3m"] },
  contrast: { kind: "contrast", words: ["slower", "fewer drums"] },
  words5: { kind: "title_word", words: ["midnight", "summer", "city", "lights", "forever"] },
} as const satisfies Record<string, SongLink>;

/** A link made by hand, by its name in `LINK_MOCKS` (the mock-ups' `link=` query). */
export function linkMock(name: string | null | undefined): SongLink | null {
  const m = Object.entries(LINK_MOCKS).find(([k]) => k === name)?.[1];
  return m ? { kind: m.kind, words: [...m.words] } : null;
}

/**
 * The link caption over the blend story (SH-10): each mock link 11 s before the transition,
 * inside the link caption's window (it follows the why caption, from 14 s to 8 s before), with
 * the words it should say.
 */
export function linkFrames(
  v: Visuals,
): { name: string; story: Story; at: number; link: string; caption: string }[] {
  const blend = storyTransition(v, "blend");
  return Object.keys(LINK_MOCKS).map((key) => ({
    name: `link-${key}`,
    story: "blend" as const,
    at: blend.start_s - (WHY_LEAD_S - 9),
    link: key,
    caption: linkText(linkMock(key)) ?? "",
  }));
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

/** The recorded transition an audition settled (TX-04, SH-10): the engine rendered it before
 * it played and it passed as planned. */
export function auditionedTransition(): TransitionDetailView {
  const t = Object.values(recordedVisuals.transitions.auditioned)[0];
  if (!t?.audition) throw new Error("no recorded auditioned transition");
  return structuredClone(t);
}

/** The recorded auditioned transition as a repair would have left it (SH-10; the fixture
 * songs passed at the first render, so the repair is made here): its first pick failed on a
 * vocal cut, the repair that leaves later passed with the recorded numbers. */
export function repairedTransition(): TransitionDetailView {
  const t = auditionedTransition();
  const a = t.audition;
  const c = a?.candidates[0];
  if (!a || !c) throw new Error("no recorded candidate");
  t.audition = {
    ...a,
    renders: 2,
    repairs: ["later_exit"],
    candidates: [
      { ...c, failures: ["vocal cut mid-line"] },
      { ...c, repair: "later_exit" },
    ],
    chosen: 1,
  };
  return t;
}

/** What a played transition that was auditioned measures: its audition's numbers (TX-04: the
 * live process does not measure it again). */
export function measuredByAudition(d: TransitionDetailView): TransitionDetailView["measured"] {
  const a = d.audition;
  const c = a && a.chosen !== null ? a.candidates[a.chosen] : undefined;
  if (!c || c.hole_lu === null || c.jump_db === null) return null;
  return {
    ...MEASURED_OK,
    beat_median_ms: null,
    hole_lu: c.hole_lu,
    jump_db: c.jump_db,
    passed: c.failures.length === 0,
    failures: c.failures,
  };
}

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
    /** What links the incoming song to the set (TX-11): a key of `LINK_MOCKS`. */
    link?: string;
  } = {},
): (t: number) => Moments {
  const tr = storyTransition(v, story, o);
  if (o.cause) tr.cause = o.cause;
  const link = linkMock(o.link);
  if (link) tr.spec = { ...tr.spec, link };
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
