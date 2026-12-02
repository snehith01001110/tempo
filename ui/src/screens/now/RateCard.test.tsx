import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { fakeClient, renderApp } from "../../test/render-app.tsx";
import { status, transition } from "../../test/status.ts";

const card = () => screen.getByRole("region", { name: "Rate the transition" });

const running = (over = {}) =>
  status({
    now_s: 110,
    transition: transition("a", "b", { id: "s-1:1", rateable_until_s: 310, ...over }),
  });

test("no card while nothing can be rated", () => {
  const { socket } = renderApp();
  act(() => socket().send(status()));
  expect(screen.queryByRole("region", { name: "Rate the transition" })).toBeNull();
  // A transition that can no longer be rated: no card either.
  act(() => socket().send(running({ rateable_until_s: null })));
  expect(screen.queryByRole("region", { name: "Rate the transition" })).toBeNull();
});

test("one tap rates; reasons toggle and update the rating", async () => {
  const client = fakeClient();
  const { socket } = renderApp(client);
  act(() => socket().send(running()));
  expect(within(card()).getByText(/Long blend, bass swap into b/)).toBeInTheDocument();
  await userEvent.click(within(card()).getByRole("button", { name: /Bad/ }));
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "down", reasons: [] },
  });
  expect(within(card()).getByRole("status")).toHaveTextContent("Saved");
  // Six reasons first, chosen for the technique, then "More".
  const chips = within(card()).getAllByRole("button", { pressed: false });
  expect(chips.map((c) => c.textContent)).toContain("Off beat1");
  await userEvent.click(within(card()).getByRole("button", { name: /Off beat/ }));
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "down", reasons: ["off_beat"] },
  });
  expect(within(card()).getByRole("button", { name: /Off beat/ })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await userEvent.click(within(card()).getByRole("button", { name: "More…" }));
  expect(within(card()).getByRole("button", { name: "Too busy" })).toBeInTheDocument();
});

test("keys: G, B and the numbers", async () => {
  const client = fakeClient();
  const { socket } = renderApp(client);
  act(() => socket().send(running({ template: "echo_out" })));
  await userEvent.keyboard("g");
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "up", reasons: [] },
  });
  await userEvent.keyboard("1");
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "up", reasons: ["smooth"] },
  });
  await userEvent.keyboard("b");
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "down", reasons: [] },
  });
  await userEvent.keyboard("1");
  // Echo out's first down reason.
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "down", reasons: ["level_dipped"] },
  });
});

test("a refused rating says why and can be retried", async () => {
  let accept = false;
  const client = fakeClient({
    async rate() {
      return {
        request_id: "r",
        accepted: accept,
        effective_at_s: null,
        message: accept ? "rated" : "too late to rate, or no such transition",
      };
    },
  });
  const { socket } = renderApp(client);
  act(() => socket().send(running()));
  await userEvent.click(within(card()).getByRole("button", { name: /Good/ }));
  expect(within(card()).getByRole("status")).toHaveTextContent("Not saved: too late to rate");
  accept = true;
  await userEvent.click(within(card()).getByRole("button", { name: "Retry" }));
  expect(within(card()).getByRole("status")).toHaveTextContent("Saved");
});

test("the last transition can still be rated after it ends, with its saved rating", () => {
  const { socket } = renderApp();
  act(() =>
    socket().send(
      status({
        now_s: 200,
        last_transition: transition("a", "b", {
          id: "s-1:1",
          rateable_until_s: 310,
          rating: { verdict: "down", reasons: ["too_long"] },
        }),
      }),
    ),
  );
  expect(within(card()).getByRole("button", { name: /Bad/ })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  expect(within(card()).getByRole("button", { name: /Too long/ })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  expect(within(card()).getByRole("status")).toHaveTextContent("you can still change it");
});

test("the Health view counts ratings", () => {
  window.location.hash = "#/health";
  const { socket } = renderApp();
  act(() =>
    socket().send(
      status({
        feedback: {
          set_played: 22,
          set_rated: 14,
          set_up: 10,
          set_down: 4,
          all_played: 40,
          all_rated: 30,
          all_up: 20,
          all_down: 10,
        },
      }),
    ),
  );
  expect(screen.getByText(/rated 14 of 22 transitions · 10 up, 4 down/)).toBeInTheDocument();
  window.location.hash = "";
});
