import { clock, countdown, minutes, trackLabel } from "./format.ts";

test("clock matches the dj console's h:mm:ss", () => {
  expect(clock(0)).toBe("0:00:00");
  expect(clock(412.6)).toBe("0:06:53");
  expect(clock(4321.4)).toBe("1:12:01");
  expect(clock(-3)).toBe("0:00:00");
  expect(clock(null)).toBe("0:00:00");
});

test("minutes for positions in a track", () => {
  expect(minutes(83.9)).toBe("1:23");
  expect(minutes(5)).toBe("0:05");
  expect(minutes(null)).toBe("0:00");
});

test("a track is named by its tags, else its file name", () => {
  expect(trackLabel({ name: "f", title: "Morning", artist: "Ana" })).toBe("Ana – Morning");
  expect(trackLabel({ name: "f", title: "Morning", artist: null })).toBe("Morning");
  expect(trackLabel({ name: "house_124_am", title: "  ", artist: "Ana" })).toBe("house_124_am");
  expect(trackLabel({ name: "house_124_am", title: null, artist: null })).toBe("house_124_am");
});

test("countdowns", () => {
  expect(countdown(400, 401)).toBe("now");
  expect(countdown(412.6, 400)).toBe("in 13 s");
  expect(countdown(465, 400)).toBe("in 1:05");
});
