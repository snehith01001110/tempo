// Techniques in words (SH-10, ADR 0031): each family's plain name and its intent in one
// sentence, and what the planner chose for one transition (its parameters: ADR 0033, 0051 to
// 0053) as a short phrase. The gate, the captions, the up-next card, the mix panel, the result
// chip and the inspector all name a transition through these.

import type { TechniqueParams, TemplateKind } from "../api/types.gen.ts";
import { TEMPLATE_LABELS } from "../screens/now/templates.ts";

/** Each technique's musical intent, in one sentence (from its doc comment in `dj-core`). A
 * `Record` over the generated union: a family added in the engine fails the type check here
 * until it has one. */
export const INTENT: Record<TemplateKind, string> = {
  blend_bass_swap:
    "The long blend of beat-matched dance music: both songs play together and the bass swaps from one to the other on a phrase, so only one bassline ever plays.",
  quick_blend:
    "A short beat-matched blend when there is no room for a long one: the old song is swept out with a rising high-pass while the new one lands on its phrase.",
  tempo_ramp_blend:
    "A beat-matched blend across a bigger tempo gap: the tempo moves gradually before, during and after the overlap, so each song plays at its own speed outside it.",
  echo_out:
    "Works for any pair: the old song's last phrase feeds an echo and stops on a phrase, and the new song drops on its one while the echo fades.",
  filter_fade:
    "A filter sweep carries one song out while the other comes in across a passage without beats, so mismatched beats never play together.",
  cut_on_one:
    "A clean edit on a phrase: the old song stops and the new one starts on its one, the classic way to switch genre.",
  plain_crossfade:
    "A crossfade without beat alignment: the fallback when the analysis is missing or not trusted.",
  vocal_safe_blend:
    "A blend that keeps the two vocals apart: the new song's drums come first, and its vocal waits until the old song's line is over.",
  part_swap:
    "The songs trade parts one at a time, drums, then bass, then music, then vocal, so each part plays from one song at a time.",
  drums_bridge:
    "Only the old song's drums carry the beat under the new song's music, so no two keys ever sound together.",
  acapella_bridge:
    "One song's vocal sings alone over the other song's beat and music: never two vocals at once.",
  mashup_passage:
    "One song's vocal sings over the other song's beat and music for a passage, in a key that fits: never two vocals at once.",
  half_double_time:
    "A blend between songs a tempo octave apart (70 with 140): one groove at a time, the drums handing over at the bass swap.",
  tease_recall:
    "A few bars of the new song's hook play under the old song and go away; the new song arrives for real later, on that hook.",
  loop_in:
    "A bar of the new song's beat loops under the old song to make the intro it never had, then runs on into the song.",
  echo_hold:
    "The old song's last bar freezes in the echo and spins without its bass, then the new song drops on its one.",
  reverb_wash:
    "The old song dissolves into a reverb tail over a few beats while the new song enters on its one.",
  roll_drop:
    "The old song's last bar loops shorter and shorter under a rising filter, then the new song lands.",
  drop_swap:
    "The old song's build plays, and where its own drop would land, the new song's drop lands instead.",
  double_drop:
    "Both songs' drops play together for 8 or 16 bars with one bass, then the old song leaves.",
  reset:
    "The old song slows to a stop like a turntable (or spins back), clearing the floor before a very different song.",
};

/** What a phrase about one transition is worked out from: its family and, once the detail is
 * known, the parameters the planner chose (absent in records before TX-02). */
export interface TechniqueSpec {
  template: TemplateKind;
  params?: TechniqueParams | null;
}

/** The family's plain name: "Echo out", "Tease and recall". */
export const familyName = (t: TemplateKind) => TEMPLATE_LABELS[t];

/**
 * The transition's name in plain words: the family's, unless its parameters make it another
 * move to the ear ("Vocal echo out" when only the old song's voice is echoed out; a reset
 * is a "Brake to a stop" or a "Spin-back").
 */
export function techniqueName(s: TechniqueSpec): string {
  const p = s.params;
  if (s.template === "echo_out" && p?.echo?.vocal_only) return "Vocal echo out";
  if (s.template === "reset" && p?.moment)
    return p.moment.spin_back ? "Spin-back" : "Brake to a stop";
  return familyName(s.template);
}

/** Who is who in a phrase: the leaving song and the arriving one ("this song", "the next
 * song"; "A", "B"; "the old song", "the new song"), and the leaving song's beats per bar. */
export interface Roles {
  a: string;
  b: string;
  beatsPerBar?: number;
}

const plural = (n: number, one: string, many = `${one}s`) =>
  `${n.toLocaleString("en")} ${n === 1 ? one : many}`;
const beats = (n: number) => plural(n, "beat");
const bars = (n: number) => plural(n, "bar");

/** ½, ¾, 1, 1½: an echo's delay in beats as a musician says it. */
export function beatFraction(b: number): string {
  const whole = Math.floor(b + 1e-9);
  const rest = b - whole;
  const part =
    Math.abs(rest) < 0.01
      ? ""
      : Math.abs(rest - 0.5) < 0.01
        ? "½"
        : Math.abs(rest - 0.25) < 0.01
          ? "¼"
          : Math.abs(rest - 0.75) < 0.01
            ? "¾"
            : null;
  if (part === null) return b.toFixed(2);
  return whole === 0 ? part || "0" : `${whole}${part}`;
}

const SWAP: Record<string, string> = {
  early: "the bass swaps early",
  middle: "the bass swaps halfway",
  late: "the bass swaps late",
};

/** Families whose length is the overlap the why caption counts in bars ("over 16 bars").
 * The others say their own length in their phrase, or have none to say. */
const OVERLAP: Record<TemplateKind, boolean> = {
  blend_bass_swap: true,
  quick_blend: true,
  tempo_ramp_blend: true,
  echo_out: true,
  filter_fade: true,
  cut_on_one: false,
  plain_crossfade: true,
  vocal_safe_blend: true,
  part_swap: true,
  drums_bridge: true,
  acapella_bridge: true,
  mashup_passage: false,
  half_double_time: true,
  tease_recall: false,
  loop_in: false,
  echo_hold: false,
  reverb_wash: false,
  roll_drop: false,
  drop_swap: false,
  double_drop: false,
  reset: false,
};

/** Whether "over N bars" says this family's length. */
export const saysOverlap = (t: TemplateKind) => OVERLAP[t];

/**
 * What the planner chose for this transition, in a short phrase without a capital ("a
 * ¾-beat echo ringing 2 bars", "B's voice over A's music for 16 bars", "4 bars of the next
 * song's hook without its voice, 16 bars ahead"), or null when there is nothing to add
 * to the name (no parameters, or none that change what is heard).
 */
export function techniqueHow(s: TechniqueSpec, r: Roles): string | null {
  const p = s.params;
  if (!p) return null;
  const { a, b } = r;
  const bpb = r.beatsPerBar && r.beatsPerBar > 0 ? r.beatsPerBar : 4;
  const out: string[] = [];
  const voice = (who: "outgoing" | "incoming") =>
    who === "outgoing" ? `${a}'s voice over ${b}'s music` : `${b}'s voice over ${a}'s music`;
  switch (s.template) {
    case "blend_bass_swap":
    case "tempo_ramp_blend":
    case "half_double_time":
    case "vocal_safe_blend":
      if (p.bass_swap) out.push(SWAP[p.bass_swap] ?? "");
      break;
    case "echo_out":
      if (p.echo)
        out.push(
          `a ${beatFraction(p.echo.delay_beats)}-beat echo ringing ${bars(p.echo.tail_bars)}`,
        );
      break;
    case "filter_fade":
      if (p.filter) {
        out.push(
          p.filter.swept === "outgoing"
            ? `${a} filtered out`
            : p.filter.swept === "incoming"
              ? `${b} filtered in`
              : "both songs filtered",
        );
        // 0.707 is no peak; a resonance a listener hears rings at the moving cutoff.
        if (p.filter.resonance > 1) out.push("with a ringing peak");
      }
      break;
    case "cut_on_one":
      out.push(
        p.cut_gap_beats > 0
          ? `${beats(p.cut_gap_beats)} of silence before ${b}'s one`
          : `straight onto ${b}'s one`,
      );
      break;
    case "acapella_bridge":
      if (p.acapella) out.push(voice(p.acapella));
      break;
    case "mashup_passage":
      if (p.acapella)
        out.push(`${voice(p.acapella)}${p.mashup ? ` for ${bars(p.mashup.bars)}` : ""}`);
      else if (p.mashup) out.push(`for ${bars(p.mashup.bars)}`);
      break;
    case "tease_recall":
      if (p.tease)
        out.push(
          `${bars(p.tease.bars)} of ${b}'s hook${p.tease.vocal ? "" : " without its voice"}, ${bars(
            p.tease.gap_bars,
          )} ahead`,
        );
      break;
    case "loop_in":
      if (p.loop_in) out.push(`a bar of ${b} played ${plural(p.loop_in.passes, "time")}`);
      break;
    case "echo_hold":
      if (p.moment) out.push(`${a}'s last bar held for ${beats(p.moment.beats)}`);
      break;
    case "reverb_wash":
      if (p.moment) out.push(`${a} washed out over ${beats(p.moment.beats)}`);
      break;
    case "roll_drop":
      if (p.moment) {
        out.push(`rolling over ${beats(p.moment.beats)}`);
        if (p.moment.gap_beats > 0) out.push(`${beats(p.moment.gap_beats)} of silence`);
      }
      break;
    case "drop_swap":
      out.push(`${b}'s drop where ${a}'s would land`);
      break;
    case "double_drop":
      if (p.moment && p.moment.beats > 0) {
        const n = p.moment.beats / bpb;
        out.push(
          `both drops together for ${Number.isInteger(n) ? bars(n) : beats(p.moment.beats)}`,
        );
      }
      break;
    case "reset":
      if (p.moment) out.push(`over ${beats(p.moment.beats)}`);
      break;
    case "quick_blend":
    case "plain_crossfade":
    case "part_swap":
    case "drums_bridge":
      break;
  }
  if (p.moment?.riser) out.push("with a riser");
  const words = out.filter((w) => w.length > 0);
  return words.length > 0 ? words.join(", ") : null;
}

/** The phrase as a sentence: "B's voice over A's music for 16 bars." */
export function howSentence(s: TechniqueSpec, r: Roles): string | null {
  const h = techniqueHow(s, r);
  return h ? `${h.charAt(0).toUpperCase()}${h.slice(1)}.` : null;
}
