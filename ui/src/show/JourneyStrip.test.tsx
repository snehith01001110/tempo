// The journey strip as a view (SH-09): one Tab stop, arrows between ticks, a tick named in
// words when hovered or focused, a click opening the inspector on it.
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { JourneyStrip } from "./JourneyStrip.tsx";
import { describeJourney } from "./journey.ts";
import { manyEnergy, manySongs } from "./lookbook.ts";

const steps = manySongs(5);
const journey = describeJourney({
  played: steps.slice(0, 2),
  running: null,
  upcoming: steps.slice(2),
  playing: {
    track: steps[1]?.to ?? { id: "", name: "", title: null, artist: null },
    position_s: 10,
    duration_s: 100,
  },
  energy: manyEnergy,
});

test("one Tab stop; the arrows move between ticks; hover and focus name; a click opens", async () => {
  const opened: string[] = [];
  render(<JourneyStrip journey={journey} onOpen={(id) => opened.push(id)} />);
  const group = screen.getByRole("group", { name: "The set: 5 songs, 2 transitions played" });
  const ticks = screen.getAllByRole("button");
  expect(ticks.map((t) => t.tabIndex)).toEqual([0, -1, -1, -1]);
  await userEvent.tab();
  expect(ticks[0]).toHaveFocus();
  // Focus names it, in words.
  expect(group).toHaveTextContent(
    /house_124_am \(1\) → drift_linear_122_126 \(2\) · .* · rated good/,
  );
  await userEvent.keyboard("{ArrowRight}{ArrowRight}");
  expect(ticks[2]).toHaveFocus();
  expect(ticks[2]).toHaveAccessibleName(/· planned$/);
  await userEvent.keyboard("{End}");
  expect(ticks[3]).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  expect(opened).toEqual(["set:4"]);
  await userEvent.click(ticks[1] as HTMLElement);
  expect(opened).toEqual(["set:4", "set:2"]);
});

test("without an inspector the ticks only name; nothing at all draws nothing", () => {
  const { container, rerender } = render(<JourneyStrip journey={journey} />);
  expect(screen.queryAllByRole("button")).toEqual([]);
  expect(screen.getAllByRole("img").length).toBe(4);
  rerender(<JourneyStrip journey={{ segments: [], ticks: [], position: null }} />);
  expect(container).toBeEmptyDOMElement();
});
