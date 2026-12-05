import { act, screen, waitFor, within } from "@testing-library/react";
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
    predicted_gates: 0,
    tempo: 0.01,
    energy: 0.01,
    variety: 0,
    link: 0,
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
  style: 0.5,
  link: null,
};

test("the set log lists transitions and opens one", async () => {
  window.location.hash = "#/log";
  const c = fakeClient({ getSetLog: async () => ({ session_id: "s-1", transitions: [entry] }) });
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  // In the sheet (the journey's tick for it is a button too, with the same words).
  const sheet = await screen.findByRole("dialog", { name: "Set log" });
  const row = await within(sheet).findByRole("button", { name: /a → b/ });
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

test("a row opens the inspector on it: the sheet closes, never two levels; Esc and I close it", async () => {
  window.location.hash = "#/log";
  const asked: string[] = [];
  const c = fakeClient({
    getSetLog: async () => ({ session_id: "s-1", transitions: [entry] }),
    getTransition: async (id: string) => {
      asked.push(id);
      return null;
    },
  });
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  const sheet = await screen.findByRole("dialog", { name: "Set log" });
  await userEvent.click(await within(sheet).findByRole("button", { name: /a → b/ }));
  await userEvent.click(within(sheet).getByRole("button", { name: "Open in the inspector" }));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "Set log" })).toBeNull());
  expect(window.location.hash).toBe("#/");
  const panel = await screen.findByRole("complementary", { name: "Inspector" });
  expect(panel).toHaveFocus();
  expect(asked).toContain("s-1:1");
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("complementary", { name: "Inspector" })).toBeNull();
  // I opens it on the next transition, and closes it again.
  await userEvent.keyboard("i");
  expect(await screen.findByRole("complementary", { name: "Inspector" })).toBeInTheDocument();
  await userEvent.keyboard("i");
  expect(screen.queryByRole("complementary", { name: "Inspector" })).toBeNull();
  window.location.hash = "";
});
