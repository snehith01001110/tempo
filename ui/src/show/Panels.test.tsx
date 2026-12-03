// The console's Now screen at the owner's request (ADR 0031): the Up next card, the planner's
// choice revealed in it, and the mix panel, as pure functions of data and an output time.
import { render, screen, within } from "@testing-library/react";
import { fixtureVisuals, storyMoments, storyTransition } from "./lookbook.ts";
import { MixPanel, UpNextCard } from "./Panels.tsx";
import { MIX_FADE_S, MIX_LEAD_S, MIX_TAIL_S, mixAt, type UpNext, untilMix } from "./upnext.ts";

const v = fixtureVisuals();
const blend = storyTransition(v, "blend");
const to = v.details.get(blend.to);
if (!to) throw new Error("no recorded incoming song");
const next: UpNext = {
  track: { id: to.track.id, name: to.track.name, title: null, artist: "An Artist" },
  art: false,
  template: blend.template,
  start_s: blend.start_s,
  skipping: false,
};

test("the mix panel's window: from shortly before the start to shortly after the end", () => {
  expect(mixAt(blend.start_s - MIX_LEAD_S - 0.1, [blend])).toBeNull();
  expect(mixAt(blend.start_s - MIX_LEAD_S, [blend])?.opacity).toBe(0);
  expect(mixAt(blend.start_s - MIX_LEAD_S + MIX_FADE_S, [blend])?.opacity).toBeCloseTo(1, 6);
  expect(mixAt(blend.start_s, [null, blend])?.d.id).toBe(blend.id);
  expect(mixAt(blend.end_s + MIX_TAIL_S - MIX_FADE_S / 2, [blend])?.opacity).toBeCloseTo(0.5, 6);
  expect(mixAt(blend.end_s + MIX_TAIL_S + 0.1, [blend])).toBeNull();
});

test("time until the mix: whole seconds rounded up, none once it began", () => {
  expect(untilMix(next, blend.start_s - 61.2)).toBe(62);
  expect(untilMix(next, blend.start_s)).toBeNull();
});

test("the Up next card: the song, its artist, the technique and the time until the mix", () => {
  render(<UpNextCard n={next} t={blend.start_s - 77} tiles={null} reduceMotion={false} />);
  const card = screen.getByRole("region", { name: "Up next" });
  expect(card).toHaveTextContent("Up next");
  expect(card).toHaveTextContent("in 1:17");
  expect(card).toHaveTextContent(to.track.name);
  expect(card).toHaveTextContent("An Artist");
  expect(card).toHaveTextContent("Long blend, bass swap");
});

test("the choice revealed: what was weighed, with costs, then the chosen one; then the card", () => {
  const since = blend.start_s - 40;
  const at = (dt: number) => storyMoments(v, "blend", { since })(since + dt).tiles;
  const rise = at(1);
  expect(rise?.phase).toBe("rise");
  const { unmount } = render(
    <UpNextCard n={next} t={since + 1} tiles={rise ?? null} reduceMotion={false} />,
  );
  const card = screen.getByRole("region", { name: "Up next" });
  expect(card).toHaveTextContent(
    new RegExp(`^Considered ${blend.shortlist.length} songs · chose ${to.track.name}`),
  );
  const rows = within(card).getAllByRole("listitem");
  expect(rows.length).toBe(Math.min(3, blend.shortlist.length));
  // Costs from the plan, cheapest first, the chosen one among them.
  const costs = rows.map((r) => Number(within(r).getByTitle("Cost: lower is better").textContent));
  expect([...costs].sort((a, b) => a - b)).toEqual(costs);
  unmount();
  // Choosing: the chosen row is marked, the others fade.
  const choose = at(3);
  expect(choose?.phase).toBe("choose");
  render(<UpNextCard n={next} t={since + 3} tiles={choose ?? null} reduceMotion={false} />);
  const marked = screen
    .getAllByRole("listitem")
    .filter((r) => r.getAttribute("data-chosen") === "true");
  expect(marked).toHaveLength(1);
  expect(marked[0]).toHaveTextContent(to.track.name);
  // After the reveal the card is the card again.
  expect(at(5)?.phase).toBe("stay");
});

test("the mix panel: who goes to whom, how, and the mixer's moves with now", () => {
  const t = blend.start_s + 3;
  const name = (id: string) => v.details.get(id)?.track.name ?? id;
  const { container } = render(<MixPanel d={blend} t={t} opacity={1} name={name} />);
  const panel = screen.getByRole("region", { name: "The mix" });
  expect(panel).toHaveTextContent("Mixing");
  expect(panel).toHaveTextContent(`A ${name(blend.from)}`);
  expect(panel).toHaveTextContent(`→ B ${name(blend.to)}`);
  expect(panel).toHaveTextContent("Long blend, bass swap");
  expect(panel).toHaveTextContent("The mixer · A solid, B dashed");
  expect(container.querySelector("svg")).not.toBeNull();
  // Before it starts it counts down; after, it says so.
  const before = render(<MixPanel d={blend} t={blend.start_s - 5} opacity={1} name={name} />);
  expect(before.container).toHaveTextContent("In 5 s");
});
