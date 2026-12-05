// One line of why the DJ chose a song (HU-17), built from facts about the pair and the part
// of its score that hurt most. The rules live here and nowhere else.

import type { CostParts, TrackDetailView } from "../api/types.gen.ts";
import { parseKeyCode, keyRelation as relation } from "../design/keys.ts";
import { PART_ORDER } from "../host/kit.tsx";

/** What a part costing much says in words. */
const HURT: Record<keyof CostParts, string> = {
  technique: "a plain technique",
  key: "keys clash",
  moment: "an awkward moment",
  overlap: "two bodies overlap",
  level: "the level drops",
  predicted_hole: "a dip is likely",
  predicted_jump: "a jump is likely",
  predicted_gates: "a gate would fail",
  tempo: "tempos far apart",
  energy: "the energy jumps",
  variety: "it repeats what just played",
  link: "a link",
};

/** A part counts as what hurt when it is at least this share of the score, and this big. */
const HURT_SHARE = 0.25;
const HURT_MIN = 0.05;

/** The pair's key relation in words, from their key codes. */
export function keyRelation(
  a: string | null | undefined,
  b: string | null | undefined,
): string | null {
  return relation(parseKeyCode(a), parseKeyCode(b));
}

export function why(
  from: TrackDetailView | null | undefined,
  to: TrackDetailView | null | undefined,
  parts: CostParts,
): string {
  const facts: string[] = [];
  const key = keyRelation(from?.track.key_code, to?.track.key_code);
  if (key) facts.push(key);
  const [a, b] = [from?.track.bpm, to?.track.bpm];
  if (a && b) {
    const gap = Math.min(...[1, 2, 0.5].map((k) => Math.abs(b / k - a)));
    facts.push(gap < 0.5 ? "same tempo" : `${gap.toFixed(0)} BPM apart`);
  }
  const [ea, eb] = [from?.track.energy, to?.track.energy];
  if (ea != null && eb != null) {
    facts.push(eb > ea + 0.05 ? "energy up" : eb < ea - 0.05 ? "energy down" : "energy level");
  }
  const total = PART_ORDER.reduce((s, k) => s + Math.max(0, parts[k] ?? 0), 0);
  const worst = PART_ORDER.reduce(
    (m, k) => ((parts[k] ?? 0) > (parts[m] ?? 0) ? k : m),
    PART_ORDER[0] ?? "tempo",
  );
  if ((parts[worst] ?? 0) >= HURT_MIN && (parts[worst] ?? 0) >= HURT_SHARE * total)
    facts.push(HURT[worst]);
  return facts.join(" · ");
}
