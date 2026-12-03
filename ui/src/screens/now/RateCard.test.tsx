import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { fakeClient, renderApp } from "../../test/render-app.tsx";
import { status, transition } from "../../test/status.ts";
import { ACK_MS, REASONS_IDLE_MS } from "./RateCard.tsx";

const NAME = { name: "Rate the transition" } as const;
const card = () => screen.getByRole("region", NAME);
const noCard = () => expect(screen.queryByRole("region", NAME)).toBeNull();
const handle = () => within(card()).getByRole("button", { name: /Rate/, expanded: false });
const expand = () => userEvent.click(handle());

const running = (over = {}) =>
  status({
    now_s: 110,
    transition: transition("a", "b", { id: "s-1:1", rateable_until_s: 310, ...over }),
  });

beforeEach(() => localStorage.clear());
afterEach(() => vi.useRealTimers());

test("no card while nothing can be rated", () => {
  const { socket } = renderApp();
  act(() => socket().send(status()));
  noCard();
  // A transition that can no longer be rated: no card either.
  act(() => socket().send(running({ rateable_until_s: null })));
  noCard();
});

test("collapsed by default: a slim handle, no thumbs", () => {
  const { socket } = renderApp();
  act(() => socket().send(running()));
  expect(handle()).toHaveAttribute("aria-expanded", "false");
  expect(within(card()).queryByRole("button", { name: /Good/ })).toBeNull();
  expect(within(card()).queryByText("How was that?")).toBeNull();
});

test("the handle expands, Hide collapses, and the choice is remembered", async () => {
  const { socket, unmount } = renderApp();
  act(() => socket().send(running()));
  await expand();
  const hide = within(card()).getByRole("button", { name: /Hide/ });
  expect(hide).toHaveAttribute("aria-expanded", "true");
  expect(within(card()).getByRole("button", { name: /Good/ })).toBeInTheDocument();
  expect(localStorage.getItem("dj.rate.expanded")).toBe("1");
  unmount();

  // A new page opens it as it was left.
  const again = renderApp();
  act(() => again.socket().send(running()));
  expect(within(card()).getByRole("button", { name: /Good/ })).toBeInTheDocument();
  await userEvent.click(within(card()).getByRole("button", { name: /Hide/ }));
  expect(handle()).toBeInTheDocument();
  expect(localStorage.getItem("dj.rate.expanded")).toBe("0");
  again.unmount();

  const third = renderApp();
  act(() => third.socket().send(running()));
  expect(handle()).toBeInTheDocument();
});

test("R opens and collapses the card", async () => {
  const { socket } = renderApp();
  act(() => socket().send(running()));
  await userEvent.keyboard("r");
  expect(within(card()).getByRole("button", { name: /Hide/ })).toBeInTheDocument();
  await userEvent.keyboard("r");
  expect(handle()).toBeInTheDocument();
});

test("a thumbs-up is the whole rating: a quiet Saved, then the card goes for good", async () => {
  const client = fakeClient();
  const { socket } = renderApp(client);
  act(() => socket().send(running()));
  await expand();
  await userEvent.click(within(card()).getByRole("button", { name: /Good/ }));
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "up", reasons: [] },
  });
  expect(within(card()).getByRole("status")).toHaveTextContent("Saved: rated good.");
  expect(within(card()).queryByRole("button")).toBeNull();
  await waitFor(noCard, { timeout: ACK_MS + 1000 });
  // The engine now reports the rating; the card does not come back for this transition.
  act(() =>
    socket().send(running({ rating: { verdict: "up", reasons: [] }, rateable_until_s: 320 })),
  );
  noCard();
  // The next transition asks again.
  act(() =>
    socket().send(
      status({
        now_s: 400,
        transition: transition("b", "c", { id: "s-1:2", rateable_until_s: 600 }),
      }),
    ),
  );
  expect(card()).toBeInTheDocument();
});

test("a thumbs-down waits for reasons until Done; the reasons update the rating", async () => {
  const client = fakeClient();
  const { socket } = renderApp(client);
  act(() => socket().send(running()));
  await expand();
  await userEvent.click(within(card()).getByRole("button", { name: /Bad/ }));
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "down", reasons: [] },
  });
  expect(within(card()).getByRole("status")).toHaveTextContent("Saved");
  // Six reasons first, chosen for the technique, then "More", then Done.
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
  await userEvent.click(within(card()).getByRole("button", { name: "Done" }));
  expect(within(card()).getByRole("status")).toHaveTextContent("Saved: rated bad.");
  await waitFor(noCard, { timeout: ACK_MS + 1000 });
});

test("keys work collapsed: B opens the reasons for this transition, digits pick them", async () => {
  const client = fakeClient();
  const { socket } = renderApp(client);
  act(() => socket().send(running({ template: "echo_out" })));
  await userEvent.keyboard("b");
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "down", reasons: [] },
  });
  await userEvent.keyboard("1");
  // Echo out's first down reason.
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "down", reasons: ["level_dipped"] },
  });
  // Opened for this transition only: the remembered choice stays collapsed.
  expect(localStorage.getItem("dj.rate.expanded")).toBeNull();
});

test("G collapsed rates good and acknowledges without opening", async () => {
  const client = fakeClient();
  const { socket } = renderApp(client);
  act(() => socket().send(running()));
  await userEvent.keyboard("g");
  expect(client.sent).toContainEqual({
    rate: { transition: "s-1:1", verdict: "up", reasons: [] },
  });
  expect(within(card()).getByRole("status")).toHaveTextContent("Saved: rated good.");
  await waitFor(noCard, { timeout: ACK_MS + 1000 });
});

test("the reason step times out after a pause without a touch", async () => {
  vi.useFakeTimers();
  const client = fakeClient();
  const { socket } = renderApp(client);
  act(() => socket().send(running()));
  await act(async () => {
    fireEvent.keyDown(window, { key: "b" });
  });
  expect(within(card()).getByRole("group")).toBeInTheDocument();
  await act(async () => {
    vi.advanceTimersByTime(REASONS_IDLE_MS - 100);
  });
  // A touch restarts the wait.
  await act(async () => {
    fireEvent.keyDown(window, { key: "2" });
  });
  await act(async () => {
    vi.advanceTimersByTime(REASONS_IDLE_MS - 100);
  });
  expect(within(card()).getByRole("group")).toBeInTheDocument();
  await act(async () => {
    vi.advanceTimersByTime(200);
  });
  expect(within(card()).getByRole("status")).toHaveTextContent("Saved: rated bad.");
  await act(async () => {
    vi.advanceTimersByTime(ACK_MS);
  });
  noCard();
});

test("a refused rating says why, stays for a retry, then goes", async () => {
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
  await expand();
  await userEvent.click(within(card()).getByRole("button", { name: /Good/ }));
  expect(within(card()).getByRole("status")).toHaveTextContent("Not saved: too late to rate");
  accept = true;
  await userEvent.click(within(card()).getByRole("button", { name: "Retry" }));
  expect(within(card()).getByRole("status")).toHaveTextContent("Saved");
  await waitFor(noCard, { timeout: ACK_MS + 1000 });
});

test("a transition rated before this page saw it shows no card", () => {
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
  noCard();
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
