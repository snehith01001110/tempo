import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { commands, find } from "../../test/recording.ts";
import { fakeClient, renderApp } from "../../test/render-app.tsx";
import { status } from "../../test/status.ts";
import { TEMPLATE_LABELS } from "./templates.ts";

const panel = (name: string) => screen.getByRole("region", { name });

test("playing: the track, its position, what is next", () => {
  const playing = find(
    (s) =>
      s.playing?.track.name === "house_124_am" &&
      s.playing.position_s !== null &&
      s.transition === null,
  );
  const { socket } = renderApp();
  act(() => socket().send(playing));
  const now = panel("Now playing");
  expect(within(now).getByRole("heading", { level: 3, name: "house_124_am" })).toBeInTheDocument();
  const bar = within(now).getByRole("progressbar", { name: "Position in the track" });
  // The clock may have advanced a little since the message arrived.
  expect(Number(bar.getAttribute("aria-valuenow"))).toBeCloseTo(
    playing.playing?.position_s ?? -1,
    0,
  );
  expect(bar).toHaveAttribute("aria-valuetext", expect.stringMatching(/^0:0\d of 2:5\d$/));
  expect(within(panel("Transition")).getByText("None running.")).toBeInTheDocument();
  const next = within(panel("Next")).getAllByRole("listitem");
  expect(next).toHaveLength(playing.upcoming.length);
  expect(next[0]).toHaveTextContent(playing.upcoming[0]?.to.name ?? "");
  expect(next[0]).toHaveTextContent(
    TEMPLATE_LABELS[playing.upcoming[0]?.template ?? "plain_crossfade"],
  );
});

test("requests: play_next and play_soon, in play order", () => {
  const withRequests = find((s) => s.requests.length >= 2);
  const { socket } = renderApp();
  act(() => socket().send(withRequests));
  const items = within(panel("Requests")).getAllByRole("listitem");
  expect(items).toHaveLength(withRequests.requests.length);
  const soon = withRequests.requests.find((r) => r.within !== null);
  const next = withRequests.requests.find((r) => r.within === null);
  expect(
    items.some((i) => i.textContent?.includes(`${soon?.track.name}within ${soon?.within}`)),
  ).toBe(true);
  expect(items.some((i) => i.textContent?.includes(`${next?.track.name}next`))).toBe(true);
});

test("mid-transition, before the incoming audio: no position bar, the transition named", () => {
  const mid = find((s) => s.transition !== null && s.playing?.position_s === null);
  const { socket } = renderApp();
  act(() => socket().send(mid));
  const now = panel("Now playing");
  expect(within(now).queryByRole("progressbar")).toBeNull();
  expect(within(now).getByText(/Starting/)).toBeInTheDocument();
  const t = panel("Transition");
  expect(
    within(t).getByText(TEMPLATE_LABELS[mid.transition?.template ?? "plain_crossfade"]),
  ).toBeInTheDocument();
  expect(within(t).getByText(/is out/)).toHaveTextContent(`${mid.transition?.from.name} is out`);
  // The running transition is not also listed as next.
  for (const item of within(panel("Next")).queryAllByRole("listitem")) {
    expect(item).not.toHaveTextContent(mid.transition?.to.name ?? "");
  }
});

test("after the skip: the next track is playing", () => {
  const after = find(
    (s) =>
      s.playing?.track.name === "house_48k_124" &&
      s.playing.position_s !== null &&
      s.transition === null,
  );
  const { socket } = renderApp();
  act(() => socket().send(after));
  expect(
    within(panel("Now playing")).getByRole("heading", { level: 3, name: "house_48k_124" }),
  ).toBeInTheDocument();
  expect(within(panel("Now playing")).getByRole("progressbar")).toBeInTheDocument();
});

test("Skip sends a skip and shows the acknowledgement with its countdown", async () => {
  const recordedSkip = commands().find((c) => c.command.kind === "skip");
  expect(recordedSkip?.ack.accepted).toBe(true);
  const client = fakeClient({
    sendCommand: async () => ({ ...(recordedSkip?.ack ?? (status() as never)) }),
  });
  const { socket } = renderApp(client);
  act(() => socket().send(find((s) => s.playing?.track.name === "house_124_am")));
  await userEvent.click(screen.getByRole("button", { name: "Skip" }));
  const log = screen.getByRole("log", { name: "Notifications" });
  expect(
    await within(log).findByText(/skipping · (now|in \d+ s), at 0:00:0\d/),
  ).toBeInTheDocument();
});

test("a refused skip shows the engine's reason", async () => {
  const client = fakeClient({
    sendCommand: async () => ({
      request_id: "r",
      accepted: false,
      effective_at_s: null,
      message: "no track to skip to",
    }),
  });
  const { socket } = renderApp(client);
  act(() => socket().send(status()));
  await userEvent.click(screen.getByRole("button", { name: "Skip" }));
  const log = screen.getByRole("log", { name: "Notifications" });
  expect(await within(log).findByText("Skip: refused")).toBeInTheDocument();
  expect(within(log).getByText("no track to skip to")).toBeInTheDocument();
});

test("Skip is unavailable while the engine is not live", () => {
  vi.useFakeTimers();
  try {
    const { socket } = renderApp();
    act(() => socket().send(status()));
    expect(screen.getByRole("button", { name: "Skip" })).toBeEnabled();
    act(() => vi.advanceTimersByTime(3100));
    expect(screen.getByRole("button", { name: "Skip" })).toBeDisabled();
  } finally {
    vi.useRealTimers();
  }
});

test("before the first publish there is nothing playing yet", () => {
  const { socket } = renderApp();
  act(() => socket().send(status({ playing: null, now_s: 0 })));
  expect(within(panel("Now playing")).getByText(/Nothing yet/)).toBeInTheDocument();
});
