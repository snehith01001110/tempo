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
  tempo: 0,
  energy: 0,
  ...over,
});
const track = (bpm: number, camelot: string, energy: number) =>
  ({ track: { bpm, camelot, energy } }) as unknown as TrackDetailView;

test("keys in words", () => {
  expect(keyRelation("8A", "8A")).toBe("same key");
  expect(keyRelation("8A", "8B")).toBe("relative key");
  expect(keyRelation("8A", "9A")).toBe("neighbouring key");
  expect(keyRelation("12A", "1A")).toBe("neighbouring key");
  expect(keyRelation("8A", "3B")).toBeNull();
});

test("facts, then what hurt when it is a large share", () => {
  expect(why(track(124, "8A", 0.5), track(126, "8A", 0.6), parts({ tempo: 0.02 }))).toBe(
    "same key · 2 BPM apart · energy up",
  );
  expect(why(track(124, "8A", 0.5), track(124, "3B", 0.5), parts({ level: 0.3, key: 0.1 }))).toBe(
    "same tempo · energy level · the level drops",
  );
  // Half and double time count as the same tempo.
  expect(why(track(85, "1A", 0.5), track(170, "1A", 0.5), parts())).toContain("same tempo");
});
