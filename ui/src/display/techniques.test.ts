// Techniques in words (SH-10): every family has a plain name and an intent; what the planner
// chose for a transition (TX-02, TX-06 to TX-09) reads as a short phrase.
import type { TechniqueParams, TemplateKind } from "../api/types.gen.ts";
import { TEMPLATE_LABELS } from "../screens/now/templates.ts";
import {
  beatFraction,
  howSentence,
  INTENT,
  saysOverlap,
  techniqueHow,
  techniqueName,
} from "./techniques.ts";

const none: TechniqueParams = { bass_swap: null, echo: null, filter: null, cut_gap_beats: 0 };
const roles = { a: "A", b: "B" };
const how = (template: TemplateKind, p: Partial<TechniqueParams>) =>
  techniqueHow({ template, params: { ...none, ...p } }, roles);

test("every family has a plain name and a one-sentence intent", () => {
  for (const t of Object.keys(TEMPLATE_LABELS) as TemplateKind[]) {
    expect(TEMPLATE_LABELS[t].length).toBeGreaterThan(2);
    expect(INTENT[t]).toMatch(/^[A-Z].*[.]$/);
    // One sentence: no full stop before the end.
    expect(INTENT[t].slice(0, -1)).not.toMatch(/\.\s/);
    expect(typeof saysOverlap(t)).toBe("boolean");
  }
});

test("a name changes only where the parameters make it another move to the ear", () => {
  const echo = { delay_beats: 0.75, feedback: 0.5, tail_bars: 2, vocal_only: true };
  expect(techniqueName({ template: "echo_out", params: { ...none, echo } })).toBe("Vocal echo out");
  expect(
    techniqueName({
      template: "echo_out",
      params: { ...none, echo: { ...echo, vocal_only: false } },
    }),
  ).toBe("Echo out");
  const moment = { beats: 2, gap_beats: 0, riser: false, spin_back: false };
  expect(techniqueName({ template: "reset", params: { ...none, moment } })).toBe("Brake to a stop");
  expect(
    techniqueName({
      template: "reset",
      params: { ...none, moment: { ...moment, spin_back: true } },
    }),
  ).toBe("Spin-back");
  // Records before the parameters: the family's name.
  expect(techniqueName({ template: "reset" })).toBe("Reset");
  expect(techniqueName({ template: "double_drop", params: null })).toBe("Double drop");
});

test("the parameters of the blends, the echo, the filter and the cut in words (TX-02)", () => {
  expect(how("blend_bass_swap", { bass_swap: "late" })).toBe("the bass swaps late");
  expect(how("tempo_ramp_blend", { bass_swap: "middle" })).toBe("the bass swaps halfway");
  expect(
    how("echo_out", {
      echo: { delay_beats: 0.75, feedback: 0.5, tail_bars: 2, vocal_only: false },
    }),
  ).toBe("a ¾-beat echo ringing 2 bars");
  expect(
    how("echo_out", { echo: { delay_beats: 0.5, feedback: 0.5, tail_bars: 1, vocal_only: false } }),
  ).toBe("a ½-beat echo ringing 1 bar");
  expect(how("filter_fade", { filter: { swept: "outgoing", resonance: Math.SQRT1_2 } })).toBe(
    "A filtered out",
  );
  expect(how("filter_fade", { filter: { swept: "both", resonance: 2 } })).toBe(
    "both songs filtered, with a ringing peak",
  );
  expect(how("cut_on_one", { cut_gap_beats: 1 })).toBe("1 beat of silence before B's one");
  expect(how("cut_on_one", { cut_gap_beats: 0 })).toBe("straight onto B's one");
  // Nothing to add: a quick blend, a crossfade, a family without its parameters.
  expect(how("quick_blend", {})).toBeNull();
  expect(how("plain_crossfade", {})).toBeNull();
  expect(techniqueHow({ template: "echo_out" }, roles)).toBeNull();
});

test("the stem families, mashups, teases and loop-ins in words (TX-06 to TX-08)", () => {
  expect(how("acapella_bridge", { acapella: "outgoing" })).toBe("A's voice over B's music");
  expect(how("acapella_bridge", { acapella: "incoming" })).toBe("B's voice over A's music");
  expect(how("mashup_passage", { acapella: "incoming", mashup: { bars: 16, score: 0.8 } })).toBe(
    "B's voice over A's music for 16 bars",
  );
  expect(
    how("tease_recall", { tease: { bars: 4, gap_bars: 16, hook_bar: 17, vocal: false } }),
  ).toBe("4 bars of B's hook without its voice, 16 bars ahead");
  expect(how("tease_recall", { tease: { bars: 8, gap_bars: 32, hook_bar: 33, vocal: true } })).toBe(
    "8 bars of B's hook, 32 bars ahead",
  );
  expect(how("loop_in", { loop_in: { passes: 4, release_beats: 8 } })).toBe(
    "a bar of B played 4 times",
  );
  // The part-trading families say it all in their name and intent.
  expect(how("part_swap", {})).toBeNull();
  expect(how("drums_bridge", {})).toBeNull();
});

test("the big moments in words (TX-09)", () => {
  const m = (beats: number, more: Partial<NonNullable<TechniqueParams["moment"]>> = {}) => ({
    moment: { beats, gap_beats: 0, riser: false, spin_back: false, ...more },
  });
  expect(how("echo_hold", m(4, { riser: true }))).toBe(
    "A's last bar held for 4 beats, with a riser",
  );
  expect(how("reverb_wash", m(2))).toBe("A washed out over 2 beats");
  expect(how("roll_drop", m(8, { gap_beats: 1 }))).toBe("rolling over 8 beats, 1 beat of silence");
  expect(how("drop_swap", m(0))).toBe("B's drop where A's would land");
  expect(how("double_drop", m(64))).toBe("both drops together for 16 bars");
  // In 3/4, 32 beats are not whole bars of four: beats.
  expect(
    techniqueHow(
      { template: "double_drop", params: { ...none, ...m(32) } },
      { ...roles, beatsPerBar: 3 },
    ),
  ).toBe("both drops together for 32 beats");
  expect(how("reset", m(1, { spin_back: true }))).toBe("over 1 beat");
  expect(howSentence({ template: "reset", params: { ...none, ...m(2) } }, roles)).toBe(
    "Over 2 beats.",
  );
});

test("an echo's delay as a musician says it", () => {
  expect(beatFraction(0.5)).toBe("½");
  expect(beatFraction(0.75)).toBe("¾");
  expect(beatFraction(1)).toBe("1");
  expect(beatFraction(1.5)).toBe("1½");
  expect(beatFraction(0.3)).toBe("0.30");
});
