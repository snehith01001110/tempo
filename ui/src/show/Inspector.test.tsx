// The inspector's five parts (SH-07) on the recorded transition: why this song, how they line
// up, what the hands do, what was expected and what happened, the technique's intent.
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { TrackView, TransitionDetailView } from "../api/types.gen.ts";
import { INTENT } from "../display/techniques.ts";
import { signedPct } from "../host/kit.tsx";
import { recordedVisuals } from "../test/recording.ts";
import { auditionLine, Inspector, type InspectorProps, scoreRows } from "./Inspector.tsx";
import {
  auditionedTransition,
  fixtureVisuals,
  MEASURED_OK,
  measuredByAudition,
  repairedTransition,
} from "./lookbook.ts";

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
  expect(up).toHaveTextContent(/Length\d+ bars? · \d+\.\d s/);
});

test("how they line up, the recorded roll (SH-11): one bar, and no negative zero", () => {
  const d = auditionedTransition();
  open({ detail: d, now: d.pivot_s + 4, next: false });
  const up = screen.getByRole("region", { name: "How they line up" });
  // Its incoming deck plays at 123.99996 of 123.999963 BPM: a stretch of −0.00000 %.
  expect(up).toHaveTextContent("124.0 → 124.0 BPM (+0.0 %)");
  expect(up).toHaveTextContent(/Length1 bar · 1\.4 s/);
  expect(signedPct(-0.04)).toBe("+0.0 %");
  expect(signedPct(-0.05)).toBe("−0.1 %");
  expect(signedPct(1.6)).toBe("+1.6 %");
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
  // Three columns of numbers (TX-04): the recorded plan was not auditioned yet.
  expect(
    within(exp)
      .getAllByRole("columnheader")
      .map((h) => h.textContent),
  ).toEqual(["Number", "Predicted", "Auditioned", "Measured", "Limit"]);
  expect(exp).toHaveTextContent("Not measured yet");
  expect(d.audition).toBeNull();
  expect(auditionLine(d)).toBeNull();
  const rows = scoreRows(d);
  // A dip below the quieter song's body; negative when the mix never falls below it, as in
  // the recorded plan since TX-03 (planner version 4).
  expect(rows[0]?.predicted).toMatch(/^-?\d+\.\d LU$/);
  expect(rows[0]?.predicted).toBe(`${d.prediction?.hole_lu.toFixed(1)} LU`);
  expect(rows[0]?.measured).toBe("—");
  expect(rows[0]?.auditioned).toBe("—");
});

test("auditioned (SH-10, TX-04): the third column holds the recorded audition's numbers", () => {
  const d = auditionedTransition();
  const a = d.audition;
  const c = a?.candidates[a.chosen ?? 0];
  expect(a?.mode).toBe("auditioned");
  expect(c?.rendered).toBe(true);
  const rows = scoreRows(d);
  expect(rows[0]?.auditioned).toBe(`${c?.hole_lu?.toFixed(1)} LU`);
  expect(rows[1]?.auditioned).toBe(`${c?.jump_db?.toFixed(1)} dB`);
  expect(rows[2]?.auditioned).toBe("—");
  // Passed at the first render: no repair to tell.
  expect(auditionLine(d)).toBe(`Auditioned: passed as planned (${a?.renders} render).`);
  // Played: measured by its audition, as the live process does; the panel says so.
  d.measured = measuredByAudition(d);
  open({ detail: d, next: false, now: d.end_s + 30 });
  const exp = screen.getByRole("region", { name: "What was expected, and what happened" });
  const cells = within(exp).getAllByRole("row")[1]?.querySelectorAll("td");
  expect([...(cells ?? [])].map((x) => x.textContent)).toEqual([
    rows[0]?.predicted,
    rows[0]?.auditioned,
    rows[0]?.auditioned,
    rows[0]?.limit,
  ]);
  expect(exp).toHaveTextContent("passed as planned");
  expect(exp).toHaveTextContent("Measured by its audition's render.");
  expect(exp).toHaveTextContent("Every gate met.");
});

test("the repair line: what the first pick failed and what was changed", () => {
  const d = repairedTransition();
  expect(auditionLine(d)).toBe(
    "Repaired: the first pick failed (vocal cut mid-line); leaving later passed (2 renders).",
  );
  open({ detail: d });
  const exp = screen.getByRole("region", { name: "What was expected, and what happened" });
  expect(exp).toHaveTextContent("Repaired: the first pick failed");
  expect(exp.querySelector("[data-audition]")?.getAttribute("data-audition")).toBe("auditioned");
  // Two repairs in a chain, another candidate, none passing, and the prediction alone.
  const a = d.audition;
  if (!a) throw new Error("no note");
  const c = a.candidates[0];
  if (!c) throw new Error("no candidate");
  const two = { ...d, audition: { ...a, repairs: ["later_entry", "longer"], renders: 3 } };
  expect(auditionLine(two)).toBe(
    "Repaired: the first pick failed (vocal cut mid-line); entering later, then making it longer passed (3 renders).",
  );
  const other = { ...d, audition: { ...a, repairs: [] } };
  expect(auditionLine(other)).toBe(
    "Auditioned: the first pick failed (vocal cut mid-line); candidate 2 passed (2 renders).",
  );
  const none = {
    ...d,
    audition: {
      ...a,
      chosen: 0,
      repairs: [],
      candidates: [{ ...c, failures: ["hole 2.6 LU (gate 1.5)"] }],
    },
  };
  expect(auditionLine(none)).toBe(
    "Auditioned: no candidate passed in 2 renders; the best plays (hole 2.6 LU (gate 1.5)).",
  );
  expect(scoreRows(none)[0]?.auditioned).toBe(`${c.hole_lu?.toFixed(1)} LU`);
  const predicted = {
    ...d,
    audition: {
      ...a,
      mode: "predicted" as const,
      reason: "out of time",
      candidates: [],
      chosen: null,
    },
  };
  expect(auditionLine(predicted)).toBe("Not auditioned: played from the prediction (out of time).");
  expect(scoreRows(predicted)[0]?.auditioned).toBe("—");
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

test("the technique in words: its name with its parameters, what was chosen, and the style it was planned at (SH-10)", () => {
  const d = recorded();
  d.template = "mashup_passage";
  d.spec = {
    ...d.spec,
    template: "mashup_passage",
    params: { ...d.spec.params, acapella: "incoming", mashup: { bars: 16, score: 0.8 } },
  };
  d.style = 0.75;
  const { part } = open({ detail: d });
  const tech = part("The technique");
  expect(tech).toHaveTextContent(`Mashup passage. ${INTENT.mashup_passage}`);
  expect(tech).toHaveTextContent("The new song's voice over the old song's music for 16 bars.");
  expect(screen.getByText(/Mashup passage · next/)).toHaveTextContent("style 0.75");
});

test("before the style existed, no style is said; a vocal echo-out is named so", () => {
  const d = recorded();
  d.style = null;
  d.template = "echo_out";
  d.spec = {
    ...d.spec,
    template: "echo_out",
    params: {
      ...d.spec.params,
      echo: { delay_beats: 0.75, feedback: 0.5, tail_bars: 2, vocal_only: true },
    },
  };
  const { part } = open({ detail: d });
  expect(screen.getByText(/Vocal echo out · next/)).not.toHaveTextContent("style");
  expect(part("The technique")).toHaveTextContent("A ¾-beat echo ringing 2 bars.");
});
