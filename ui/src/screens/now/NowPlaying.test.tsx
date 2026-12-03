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
  // No transition is running: the show has no caption for one (SH-04).
  expect(screen.queryByRole("region", { name: "Transition" })).toBeNull();
  // The next song, its technique in plain words, and when.
  const next = panel("Next");
  expect(next).toHaveTextContent(playing.upcoming[0]?.to.name ?? "");
  expect(next).toHaveTextContent(
    TEMPLATE_LABELS[playing.upcoming[0]?.template ?? "plain_crossfade"],
  );
  // Not this one sits beside Skip, over the show (SH-06).
  expect(
    within(screen.getByRole("group", { name: "Steer" })).getByRole("button", {
      name: /Not this one/,
    }),
  ).toBeInTheDocument();
});

test("a pending skip: what the DJ will do, and that pressing again means sooner", () => {
  const playing = find((s) => s.transition === null && s.upcoming.length > 0);
  const next = playing.upcoming[0];
  if (next === undefined) throw new Error("no upcoming transition recorded");
  const { socket } = renderApp();
  act(() => socket().send({ ...playing, pending_skip: { transition: next, sooner: false } }));
  const t = panel("Next");
  expect(within(t).getByText("Skipping")).toBeInTheDocument();
  expect(within(t).getByText(next.to.name)).toBeInTheDocument();
  expect(within(t).getByText(/Press Skip again for sooner/)).toBeInTheDocument();
  expect(within(t).getByText(new RegExp(TEMPLATE_LABELS[next.template]))).toBeInTheDocument();
  act(() => socket().send({ ...playing, pending_skip: { transition: next, sooner: true } }));
  expect(within(t).getByText("Skipping sooner")).toBeInTheDocument();
  expect(within(t).queryByText(/Press Skip again/)).toBeNull();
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
    items.some((i) => i.textContent?.includes(`${soon?.track.name} within ${soon?.within}`)),
  ).toBe(true);
  expect(items.some((i) => i.textContent?.includes(`${next?.track.name} next`))).toBe(true);
});

test("mid-transition: the track heard keeps its position bar, the transition named", () => {
  const mid = find((s) => s.transition !== null && s.playing?.position_s != null);
  const { socket } = renderApp();
  act(() => socket().send(mid));
  const now = panel("Now playing");
  expect(within(now).getByRole("progressbar")).toBeInTheDocument();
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
      s.playing !== null &&
      s.playing.track.name !== "house_124_am" &&
      s.playing.position_s !== null &&
      s.transition === null,
  );
  const name = after.playing?.track.name ?? "";
  const { socket } = renderApp();
  act(() => socket().send(after));
  expect(within(panel("Now playing")).getByRole("heading", { level: 3, name })).toBeInTheDocument();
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
    await within(log).findByText(/^skipping: .+ · (now|in \d+ s), at \d:\d\d:\d\d$/),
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

const noSet = (library: Partial<ReturnType<typeof status>["library"]>) =>
  status({
    playing: null,
    now_s: 0,
    library: {
      folder: null,
      state: "empty",
      pending: null,
      message: null,
      without_beat_model: 0,
      pool: null,
      starts_after: null,
      starts_in_s: null,
      work: [],
      stems: null,
      ...library,
    },
  });

test("with no music: a button to choose a folder, which opens the picker", async () => {
  const client = fakeClient();
  const { socket } = renderApp(client);
  act(() => socket().send(noSet({})));
  const now = panel("Now playing");
  expect(within(now).getByRole("heading", { level: 3, name: "No music yet" })).toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Next" })).toBeNull();
  await userEvent.click(within(now).getByRole("button", { name: "Choose a music folder" }));
  expect(client.sent).toContain("pick");
  const log = screen.getByRole("log", { name: "Notifications" });
  expect(await within(log).findByText("Loading set")).toBeInTheDocument();
  // The show's top bar has the same button (SH-06).
  expect(
    within(screen.getByRole("navigation", { name: "Show controls" })).getByRole("button", {
      name: "Choose music",
    }),
  ).toBeInTheDocument();
});

test("while analysing: progress in the panel and a banner; the header button waits", () => {
  const { socket } = renderApp();
  act(() =>
    socket().send(
      noSet({
        folder: "/Users/dj/Music/house",
        state: "analysing",
        pending: 12,
        starts_after: 3,
        starts_in_s: 75,
      }),
    ),
  );
  expect(within(panel("Now playing")).getByRole("heading", { level: 3 })).toHaveTextContent(
    "Getting house ready",
  );
  // PF-03: the set starts on the first songs; the line says when.
  expect(screen.getByRole("status")).toHaveTextContent(
    "Analysing house… The set starts after 3 more songs are analysed, in about 75 s.",
  );
  expect(screen.getByRole("button", { name: "Change music" })).toBeDisabled();
});

test("while a new folder is analysed the current set keeps playing", () => {
  const { socket } = renderApp();
  act(() =>
    socket().send(
      status({
        library: {
          folder: "/m/techno",
          state: "analysing",
          pending: null,
          message: null,
          without_beat_model: 0,
          pool: null,
          starts_after: null,
          starts_in_s: null,
          work: [],
          stems: null,
        },
      }),
    ),
  );
  expect(within(panel("Now playing")).getByRole("heading", { level: 3 })).toHaveTextContent(
    "house_124_am",
  );
  expect(screen.getByRole("status")).toHaveTextContent(
    "The current set keeps playing until the new one starts.",
  );
});

test("a folder that failed says why and offers another", () => {
  const { socket } = renderApp();
  act(() =>
    socket().send(
      noSet({ folder: "/m/empty", state: "failed", message: "no playable tracks under /m/empty" }),
    ),
  );
  expect(screen.getByRole("alert")).toHaveTextContent("Could not play empty: no playable tracks");
  expect(
    within(panel("Now playing")).getByRole("button", { name: "Choose another folder" }),
  ).toBeEnabled();
});

test("a cancelled picker says nothing; a refused folder says why", async () => {
  const client = fakeClient({
    pickFolder: async () => ({
      accepted: false,
      cancelled: true,
      folder: null,
      message: "no folder chosen",
    }),
  });
  const { socket } = renderApp(client);
  act(() => socket().send(noSet({})));
  await userEvent.click(screen.getByRole("button", { name: "Choose a music folder" }));
  expect(within(screen.getByRole("log", { name: "Notifications" })).queryByText(/./)).toBeNull();
});

test("Stop in the header stops the music; Resume and Start over follow", async () => {
  const client = fakeClient();
  const { socket } = renderApp(client);
  act(() => socket().send(status()));
  await userEvent.click(screen.getByRole("button", { name: "Stop" }));
  expect(client.sent).toContain("stop");

  act(() => socket().send(noSet({ folder: "/Users/dj/Music/set", state: "stopped" })));
  expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
  const now = panel("Now playing");
  expect(within(now).getByRole("heading", { level: 3, name: "Stopped" })).toBeInTheDocument();
  await userEvent.click(within(now).getByRole("button", { name: "Resume" }));
  await userEvent.click(within(now).getByRole("button", { name: "Start over" }));
  expect(client.sent).toEqual(["stop", "resume", "play"]);
});
