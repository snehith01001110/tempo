// The show as the console's screen (SH-04), on the recorded fixture songs: the words over the
// show (title block, countdown, song strip) as data and as a view, the live input's bounds and
// levels, and the still states.
import { render, screen, within } from "@testing-library/react";
import type { PlayingView } from "../api/types.gen.ts";
import { Hud } from "./Hud.tsx";
import { barsBetween, hudOf, spokenCountdown } from "./hud.ts";
import { levelOver, liveInput, meterAt, plainInput, steadyWindow } from "./live.ts";
import { fixtureVisuals, SONGS, songId, storyInput, storyTransition } from "./lookbook.ts";
import { Caption } from "./MomentsView.tsx";
import { project } from "./project.ts";
import { Still } from "./Still.tsx";
import { describeScene, glance } from "./scene.ts";

const v = fixtureVisuals();
const house = songId(v, SONGS.house);
const house48 = songId(v, SONGS.house48);
const blend = storyTransition(v, "blend");
const detail = v.details.get(house);
if (!detail) throw new Error("no recorded house_124_am");

const hudAt = (t: number) => {
  const input = storyInput(v, "blend", t);
  return hudOf(glance(input), v, {
    t,
    next: t < blend.start_s ? { start_s: blend.start_s, skipping: false, title: "next" } : null,
    fallback: null,
  });
};

test("the title block: the song holding the mix, its tempo as played, key and time left", () => {
  const m = hudAt(72);
  expect(m.track?.id).toBe(house);
  expect(m.track?.name).toBe("house_124_am");
  expect(m.bpm).toBeCloseTo(detail.track.bpm ?? 0, 3);
  expect(m.key).toBe(detail.track.key);
  // Playing at its own speed from 0 at output 0: song second 72 at output 72.
  expect(m.leftS).toBeCloseTo(detail.track.duration_s - 72, 3);
  expect(m.strip?.position).toBeCloseTo(72, 3);
  expect(m.strip?.exit).toBeCloseTo(blend.spec.outgoing_s, 6);
});

test("the countdown: seconds and bars until the mix, far from the gate and near it", () => {
  const far = hudAt(72);
  expect(far.next.inS).toBeCloseTo(blend.start_s - 72, 6);
  // Far away, bars come from where the song leaves.
  expect(far.next.bars).toBe(barsBetween(detail, 72, blend.spec.outgoing_s));
  expect(far.next.bars).toBeGreaterThan(20);
  // Near the gate, from the gate itself: 124 BPM, 10 s is a little over 5 bars.
  const near = hudAt(blend.start_s - 10);
  expect(near.next.inS).toBeCloseTo(10, 6);
  expect(near.next.bars).toBe(
    describeScene(storyInput(v, "blend", blend.start_s - 10)).gate?.barsUntil,
  );
  expect(near.next.bars).toBe(6);
  // During the blend the incoming song takes the title once it holds the mix.
  const late = hudAt(blend.start_s + (blend.end_s - blend.start_s) * 0.9);
  expect(late.track?.id).toBe(house48);
  expect(late.next.inS).toBeNull();
});

test("the words as a view: the region, the heading, the facts, the timer, the progress bar", () => {
  const m = hudAt(72);
  render(<Hud model={m} />);
  const now = screen.getByRole("region", { name: "Now playing" });
  expect(within(now).getByRole("heading", { level: 3, name: "house_124_am" })).toBeInTheDocument();
  expect(now).toHaveTextContent(`${(detail.track.bpm ?? 0).toFixed(1)} BPM`);
  expect(within(now).getByRole("timer", { name: "Next mix in" })).toHaveTextContent(/^\d:\d\d$/);
  expect(now).toHaveTextContent(`in ${m.next.bars} bars`);
  const bar = within(now).getByRole("progressbar", { name: "Position in the track" });
  const exit = blend.spec.outgoing_s;
  const at = `${Math.floor(exit / 60)}:${String(Math.floor(exit % 60)).padStart(2, "0")}`;
  expect(bar).toHaveAttribute("aria-valuetext", `1:12 of 2:51; the mix into next · ${at}`);
  expect(Number(bar.getAttribute("aria-valuenow"))).toBeCloseTo(72, 1);
});

test("the countdown speaks at 30 s and 10 s, not every second (SH-11)", () => {
  // Every tenth of a second through the minute before the blend: the words change twice.
  const said: string[] = [];
  let last = "";
  for (let t = blend.start_s - 60; t < blend.start_s + 2; t += 0.1) {
    const m = hudAt(t);
    const w = spokenCountdown(m.next, m.nextTitle);
    if (w !== last && w !== "") said.push(w);
    last = w;
  }
  expect(said).toEqual(["Next mix in 30 seconds, into next", "Next mix in 10 seconds, into next"]);
  // At the shown count: 0:31 is still silent, 0:30 speaks; 0:11 still says 30.
  const words = (inS: number, skipping = false) =>
    spokenCountdown({ inS, bars: null, skipping }, null);
  expect(words(30.01)).toBe("");
  expect(words(30)).toBe("Next mix in 30 seconds");
  expect(words(10.2)).toBe("Next mix in 30 seconds");
  expect(words(9.6, true)).toBe("Skipping in 10 seconds");
  expect(words(0)).toBe("");
  // As a view: a polite live region inside "Now playing"; the timer itself stays silent.
  render(<Hud model={hudAt(blend.start_s - 12)} />);
  const now = screen.getByRole("region", { name: "Now playing" });
  const live = now.querySelector("[aria-live]");
  expect(live).toHaveAttribute("aria-live", "polite");
  expect(live).toHaveTextContent("Next mix in 30 seconds, into next");
  expect(within(now).getByRole("timer", { name: "Next mix in" })).not.toHaveAttribute("aria-live");
});

test("the line along the bottom: time played, time left, one labelled marker for the mix", () => {
  const m = hudAt(72);
  render(<Hud model={m} />);
  const now = screen.getByRole("region", { name: "Now playing" });
  const line = within(now).getByRole("progressbar").parentElement as HTMLElement;
  // Time played, the line, time left; and above the line only the marker's words.
  expect(line.firstElementChild).toHaveTextContent("1:12");
  expect(line.lastElementChild).toHaveTextContent(
    `−${Math.floor((detail.track.duration_s - 72) / 60)}:`,
  );
  expect(within(now).getAllByText(/^→ next · \d:\d\d$/)).toHaveLength(1);
  // No waveform, no canvas, no journey: nothing else.
  expect(now.querySelector("canvas")).toBeNull();
  // Once the mix has begun there is no marker.
  const during = hudAt(blend.start_s + 1);
  render(<Hud model={during} />);
  expect(screen.getAllByText(/^→ /)).toHaveLength(1);
});

test("unknown numbers show a dash, never a made-up value", () => {
  const input = plainInput();
  const m = hudOf(glance(input), input.visuals, {
    t: 0,
    next: null,
    fallback: {
      track: { id: "x", name: "untagged", title: null, artist: null },
      position: null,
      duration: null,
    },
  });
  render(<Hud model={m} />);
  const now = screen.getByRole("region", { name: "Now playing" });
  expect(within(now).getByRole("heading", { level: 3 })).toHaveTextContent("untagged");
  expect(now).toHaveTextContent("— BPM");
  expect(within(now).getByRole("timer")).toHaveTextContent("—");
  expect(within(now).queryByRole("progressbar")).toBeNull();
});

test("the live input: the playing song plays steadily only until the transition that takes it out", () => {
  const playing: PlayingView = {
    track: { id: house, name: "house_124_am", title: null, artist: null },
    position_s: 70,
    duration_s: detail.track.duration_s,
    rate: 1,
  };
  expect(steadyWindow(house, [blend])).toEqual({ until: blend.start_s });
  expect(steadyWindow(house48, [blend])).toEqual({ from: blend.start_s });
  const facts = {
    nowS: 70,
    playing,
    details: [blend],
    next: { id: blend.id, skipping: false },
    levels: [],
    reduceMotion: false,
  };
  const before = liveInput(72, v, facts);
  expect(before.playing).toMatchObject({
    track: house,
    position: 70,
    at: 70,
    until: blend.start_s,
  });
  expect(glance(before).lead?.position).toBeCloseTo(72, 6);
  // After the blend the outgoing song is not drawn on past its end.
  const after = glance(liveInput(blend.end_s + 5, v, facts));
  expect(after.lead?.track).toBe(house48);
  expect(after.shares.map((x) => x.track)).toEqual([house48]);
});

test("levels: the meter as heard, and its power mean over 3 s", () => {
  const levels = [
    { t: 0, lufs: -30 },
    { t: 1, lufs: -10 },
    { t: 2, lufs: -10 },
    { t: 3, lufs: -10 },
  ];
  expect(meterAt(levels, 2.05)).toBe(-10);
  expect(meterAt(levels, -1)).toBe(-10);
  // Readings in (0, 3]: three at -10 LUFS.
  expect(levelOver(levels, 3)).toBeCloseTo(-10, 6);
  // Readings in (-1, 2]: -30 and two at -10, as power.
  const mean = 10 * Math.log10((10 ** -3 + 2 * 10 ** -1) / 3);
  expect(levelOver(levels, 2)).toBeCloseTo(mean, 6);
  expect(levelOver([], 2)).toBeNull();
});

test("still states: nothing chosen, analysing (it counts), failed, stopped", () => {
  const { rerender } = render(
    <Still
      kind="empty"
      folder={null}
      pending={null}
      message={null}
      actions={<button type="button">Choose a music folder</button>}
    />,
  );
  expect(screen.getByRole("heading", { level: 3, name: "No music yet" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Choose a music folder" })).toBeInTheDocument();
  rerender(<Still kind="analysing" folder="/m/Friday" pending={null} message={null} />);
  expect(screen.getByText(/Finding the songs in the folder/)).toBeInTheDocument();
  rerender(
    <Still
      kind="analysing"
      folder="/m/Friday"
      pending={107}
      startsAfter={1}
      startsInS={200}
      message={null}
    />,
  );
  expect(screen.getByRole("heading", { level: 3 })).toHaveTextContent("Getting Friday ready");
  // PF-03: what is happening, and how long it takes.
  expect(
    screen.getByText(/starts after 1 more song is analysed, in about 3 min/),
  ).toBeInTheDocument();
  expect(
    screen.getByText(/107 songs to analyse in all; the rest join the set/),
  ).toBeInTheDocument();
  rerender(<Still kind="failed" folder="/m/empty" pending={null} message="no playable tracks" />);
  expect(screen.getByRole("heading", { level: 3 })).toHaveTextContent("empty could not be played");
  rerender(<Still kind="stopped" folder="/m/Friday" pending={null} message={null} />);
  expect(screen.getByRole("heading", { level: 3, name: "Stopped" })).toBeInTheDocument();
});

test("an empty plain has no now line", () => {
  const f = project(describeScene(plainInput()), { width: 1440, height: 900 });
  expect(f.now.x1 - f.now.x0).toBe(0);
  expect(f.ridges).toHaveLength(0);
});

test("a cut's first moment: the incoming song's tempo and time left are known; no countdown once the mix began", () => {
  const cut = storyTransition(v, "cut");
  const t = cut.pivot_s + 0.05;
  const m = hudOf(glance(storyInput(v, "cut", t)), v, {
    t,
    next: { start_s: cut.start_s, skipping: false },
    fallback: null,
  });
  expect(m.track?.name).toBe("hiphop_85");
  expect(m.bpm).not.toBeNull();
  expect(m.leftS).not.toBeNull();
  expect(m.next).toEqual({ inS: null, bars: null, skipping: false });
});

test("the link caption: a region of its words; on the room display no button (SH-10)", () => {
  const m = {
    tiles: null,
    mixing: null,
    chip: null,
    caption: { kind: "link" as const, text: "Both say ‘night’" },
  };
  const { unmount } = render(<Caption m={m} />);
  const region = screen.getByRole("region", { name: "What links the songs" });
  expect(region).toHaveTextContent("Both say ‘night’");
  expect(within(region).queryByRole("button")).toBeNull();
  unmount();
  // On the console it opens the inspector, its words its description.
  render(<Caption m={m} onOpen={() => undefined} />);
  expect(screen.getByRole("button", { name: "Open the inspector" })).toHaveAccessibleDescription(
    "Both say ‘night’",
  );
});
