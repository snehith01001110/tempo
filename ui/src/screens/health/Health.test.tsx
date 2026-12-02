import { metrics } from "../../test/status.ts";
import { rows } from "./Health.tsx";

test("every number has a unit, and a sentence only when it is not fine", () => {
  const fine = rows(metrics());
  expect(fine.every((r) => r.problem === null)).toBe(true);
  expect(fine.find((r) => r.label.startsWith("Block render"))?.value).toBe("256 µs of 2666 µs");
  const bad = rows(metrics({ xruns: 2, ring_low_frames: 100, plan_errors: 1 }));
  expect(bad.filter((r) => r.problem !== null).map((r) => r.label)).toEqual([
    "Underruns",
    "Ring headroom (lowest, last second)",
    "Plan errors",
  ]);
});
