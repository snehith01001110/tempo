// The inspector's five parts (SH-07) on the recorded transition: why this song, how they line
// up, what the hands do, what was expected and what happened, the technique's intent.
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { TrackView, TransitionDetailView } from "../api/types.gen.ts";
import { recordedVisuals } from "../test/recording.ts";
import { INTENT, Inspector, type InspectorProps, scoreRows } from "./Inspector.tsx";
import { fixtureVisuals, MEASURED_OK } from "./lookbook.ts";

const visuals = fixtureVisuals();
const names = new Map<string, TrackView>(
  [...visuals.details.values()].map((d) => [d.track.id, d.track]),
);
const recorded = (): TransitionDetailView => {
  const t = Object.values(recordedVisuals.transitions.planned)[0];
  if (!t) throw new Error("no recorded transition");
  return structuredClone(t);
};

function open(over: Partial<InspectorProps> = {}) {
  const d = recorded();
  const props: InspectorProps = {
    detail: d,
    visuals,
    names,
    now: d.start_s - 30,
    next: true,
    onClose: () => undefined,
    ...over,
  };
  render(<Inspector {...props} />);
  return { d, part: (name: string) => screen.getByRole("region", { name }) };
}

test("why this song: every candidate's score and its parts, lower is better, Take beside each", async () => {
  const taken: string[] = [];
  const { d, part } = open({ onTake: (t) => taken.push(t) });
  const why = part("Why this song");
  expect(why).toHaveTextContent("Lower is better.");
  const rows = within(why).getAllByRole("listitem");
  expect(rows).toHaveLength(d.shortlist.length);
  for (const [i, c] of d.shortlist.entries()) expect(rows[i]).toHaveTextContent(c.cost.toFixed(2));
  const takes = within(why).getAllByRole("button", { name: /^Take / });
  expect(takes).toHaveLength(d.shortlist.filter((c) => !c.chosen).length);
  await userEvent.click(takes[0] as HTMLElement);
  expect(taken).toEqual([d.shortlist.find((c) => !c.chosen)?.track]);
});

test("why this song: a past transition offers no Take; one with no shortlist says why", () => {
  const d = recorded();
  d.shortlist = [];
  d.cause = "request";
  open({ detail: d, next: false, onTake: () => undefined });
  const why = screen.getByRole("region", { name: "Why this song" });
  expect(within(why).queryByRole("button")).toBeNull();
  expect(why).toHaveTextContent("A request");
});

test("how they line up: one grid, the tempos, the pitch, where it leaves and enters", () => {
  const { part } = open();
  const up = part("How they line up");
  expect(within(up).getByRole("img", { name: /one beat grid/ })).toBeInTheDocument();
  expect(up).toHaveTextContent(/Leaves.* at bar \d+/);
  expect(up).toHaveTextContent(/Enters.* at bar \d+/);
  expect(up).toHaveTextContent(/Tempo, entering\d+\.\d → \d+\.\d BPM \([+−-]?\d/);
  expect(up).toHaveTextContent(/Pitch(as recorded|[+−]\d+ st)/);
  expect(up).toHaveTextContent(/Length\d+ bars · \d+\.\d s/);
});

test("what the hands do: the moving lanes as curves", () => {
  const { part } = open();
  const hands = part("What the hands do");
  const curves = within(hands).getByRole("img");
  expect(curves.getAttribute("aria-label")).toMatch(/A fader|B fader|echo/);
});

test("what was expected and what happened: predicted and measured against the limits", () => {
  const d = recorded();
  const { part } = open({ detail: d });
  const exp = part("What was expected, and what happened");
  // Two columns of numbers until TX-04 adds the auditioned one.
  expect(
    within(exp)
      .getAllByRole("columnheader")
      .map((h) => h.textContent),
  ).toEqual(["Number", "Predicted", "Measured", "Limit"]);
  expect(exp).toHaveTextContent("Not measured yet");
  const rows = scoreRows(d);
  // A dip below the quieter song's body; negative when the mix never falls below it, as in
  // the recorded plan since TX-03 (planner version 4).
  expect(rows[0]?.predicted).toMatch(/^-?\d+\.\d LU$/);
  expect(rows[0]?.predicted).toBe(`${d.prediction?.hole_lu.toFixed(1)} LU`);
  expect(rows[0]?.measured).toBe("—");
});

test("a measured miss is said in words", () => {
  const d = recorded();
  d.measured = { ...MEASURED_OK, passed: false, hole_lu: 7.5, failures: ["level dip 7.5 LU"] };
  open({ detail: d, next: false });
  const exp = screen.getByRole("region", { name: "What was expected, and what happened" });
  expect(exp).toHaveTextContent("Level dip");
  expect(exp).toHaveTextContent("7.5 LU");
  expect(exp).toHaveTextContent("Missed: level dip 7.5 LU.");
});

test("the technique's intent in a sentence; the panel takes the focus and closes", async () => {
  let closed = 0;
  const { d, part } = open({ onClose: () => (closed += 1) });
  expect(part("The technique")).toHaveTextContent(INTENT[d.template]);
  expect(screen.getByRole("complementary")).toHaveFocus();
  await userEvent.click(screen.getByRole("button", { name: /Close/ }));
  expect(closed).toBe(1);
});

test("while the next transition is planned it says so", () => {
  open({ detail: null });
  expect(screen.getByRole("complementary")).toHaveTextContent("Planning the next transition");
});
