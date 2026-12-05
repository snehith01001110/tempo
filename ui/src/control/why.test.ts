import type { CostParts, TrackDetailView } from "../api/types.gen.ts";
import { keyRelation, why } from "./why.ts";

const parts = (over: Partial<CostParts> = {}): CostParts => ({
  technique: 0,
  key: 0,
  moment: 0,
  overlap: 0,
  level: 0,
  predicted_hole: 0,
  predicted_jump: 0,
  predicted_gates: 0,
  variety: 0,
  tempo: 0,
  energy: 0,
  link: 0,
  ...over,
});
const track = (bpm: number, key_code: string, energy: number) =>
  ({ track: { bpm, key_code, energy } }) as unknown as TrackDetailView;

test("keys in words", () => {
  expect(keyRelation("1m", "1m")).toBe("same key");
  expect(keyRelation("1m", "1d")).toBe("relative key");
  expect(keyRelation("1m", "2m")).toBe("neighbouring key");
  expect(keyRelation("12m", "1m")).toBe("neighbouring key");
  expect(keyRelation("1m", "8d")).toBeNull();
  // Codes from records before ADR 0041 compare with today's.
  expect(keyRelation("8A", "1m")).toBe("same key");
});

test("facts, then what hurt when it is a large share", () => {
  expect(why(track(124, "1m", 0.5), track(126, "1m", 0.6), parts({ tempo: 0.02 }))).toBe(
    "same key · 2 BPM apart · energy up",
  );
  expect(why(track(124, "1m", 0.5), track(124, "8d", 0.5), parts({ level: 0.3, key: 0.1 }))).toBe(
    "same tempo · energy level · the level drops",
  );
  // Half and double time count as the same tempo.
  expect(why(track(85, "6m", 0.5), track(170, "6m", 0.5), parts())).toContain("same tempo");
});
