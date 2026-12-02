import { HeardClock } from "./clock.ts";

/** A source whose heard time is `t` seconds at real time `t` (plus `start`). */
function feed(
  clock: HeardClock,
  from: number,
  to: number,
  delay: (k: number) => number,
  start = 0,
  session = "s",
) {
  let k = 0;
  for (let t = from; t < to; t += 100) {
    // The status describing time t arrives `delay` ms late.
    clock.push({ session_id: session, heard_s: start + t / 1000 }, t + delay(k++));
  }
}

test("late statuses give a clock within 10 ms of the truth, never running backwards", () => {
  const c = new HeardClock();
  let seed = 7;
  const rand = () => {
    seed = (seed * 1103515245 + 12345) % 2 ** 31;
    return seed / 2 ** 31;
  };
  const delays = Array.from({ length: 200 }, () => rand() * 80);
  let last = -Infinity;
  let worst = 0;
  for (let t = 0; t < 20_000; t += 16) {
    // Statuses due by now.
    const k = Math.floor(t / 100);
    for (let j = 0; j <= k; j++) {
      const arrive = j * 100 + (delays[j % delays.length] ?? 0);
      if (arrive <= t && arrive > t - 16)
        c.push({ session_id: "s", heard_s: (j * 100) / 1000 }, arrive);
    }
    const v = c.time(t);
    if (v === null) continue;
    expect(v).toBeGreaterThanOrEqual(last - 1e-9);
    last = v;
    if (t > 2000) worst = Math.max(worst, Math.abs(v - t / 1000));
  }
  expect(worst).toBeLessThan(0.01);
});

test("a new session jumps; a stall freezes", () => {
  const c = new HeardClock();
  feed(c, 0, 3000, () => 10);
  expect(c.time(3000)).toBeCloseTo(3.0, 1);
  feed(c, 3000, 4000, () => 10, 500, "other");
  expect(c.time(4000)).toBeCloseTo(504, 1);
  const frozen = c.time(6000);
  expect(c.time(9000)).toBe(frozen);
});
