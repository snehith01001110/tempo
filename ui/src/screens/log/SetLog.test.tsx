import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { SetLogEntry } from "../../api/types.gen.ts";
import { fakeClient, renderApp } from "../../test/render-app.tsx";
import { status, track } from "../../test/status.ts";

const entry: SetLogEntry = {
  id: "s-1:1",
  start_s: 125,
  from: track("a"),
  to: track("b"),
  template: "echo_out",
  cause: "sooner",
  cost: 0.4,
  parts: {
    technique: 0.3,
    key: 0.05,
    moment: 0.03,
    overlap: 0,
    level: 0,
    predicted_hole: 0,
    predicted_jump: 0,
    tempo: 0.01,
    energy: 0.01,
  },
  predicted: [1.2, 0.3],
  rating: { verdict: "down", reasons: ["too_abrupt"] },
  measured: {
    passed: false,
    hole_lu: 3.4,
    jump_db: 0.2,
    beat_median_ms: null,
    failures: ["hole 3.4 LU (gate 3.0)"],
    mix_start_s: 100,
    mix_lufs: [],
  },
};

test("the set log lists transitions and opens one", async () => {
  window.location.hash = "#/log";
  const c = fakeClient({ getSetLog: async () => ({ session_id: "s-1", transitions: [entry] }) });
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  const row = await screen.findByRole("button", { name: /a → b/ });
  expect(row).toHaveTextContent("Echo out");
  expect(row).toHaveTextContent("Skip, sooner");
  expect(row).toHaveTextContent("gate missed");
  // In words, not a thumb or a coloured badge (SH-08: colours mean sound over the show).
  expect(row).toHaveTextContent("rated bad");
  expect(row.textContent).not.toMatch(/👍|👎/);
  await userEvent.click(row);
  const list = within(screen.getByRole("dialog", { name: "Set log" })).getByRole("list");
  expect(within(list).getByText(/dip 3.4 LU/)).toBeInTheDocument();
  expect(within(list).getByText("hole 3.4 LU (gate 3.0)")).toBeInTheDocument();
  window.location.hash = "";
});
