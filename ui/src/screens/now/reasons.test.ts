import { reasonsFor } from "./reasons.ts";

test("four reasons for the technique, then the host's habits", () => {
  const plain = reasonsFor("down", "echo_out");
  expect(plain.slice(0, 4)).toEqual([
    "level_dipped",
    "too_abrupt",
    "wrong_moment",
    "cut_good_part",
  ]);
  const habit = reasonsFor("down", "echo_out", { wrong_song: 5, off_beat: 2 });
  expect(habit.slice(0, 6)).toEqual([
    "level_dipped",
    "too_abrupt",
    "wrong_moment",
    "cut_good_part",
    "wrong_song",
    "off_beat",
  ]);
  expect(new Set(habit).size).toBe(13);
  expect(reasonsFor("up", "echo_out", { creative: 3 })[0]).toBe("creative");
});
