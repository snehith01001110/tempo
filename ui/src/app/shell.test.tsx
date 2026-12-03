import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { replayClient, replaySocket } from "../api/mock.ts";
import { StatusStore } from "../api/status.ts";
import { recordedLibrary, recordedSet } from "../test/recording.ts";
import { fakeClient, renderApp } from "../test/render-app.tsx";
import { status } from "../test/status.ts";
import { App } from "./App.tsx";
import { ackToast, useCommand } from "./commands.ts";
import { ErrorBoundary } from "./ErrorBoundary.tsx";

afterEach(() => {
  window.location.hash = "";
  vi.useRealTimers();
});

// The header with the set clock is on the views other than the show (SH-06).
test("connecting, then live with the set clock and no banner", async () => {
  window.location.hash = "#/log";
  const { socket } = renderApp();
  expect(screen.getByRole("status")).toHaveTextContent("Connecting to the engine");
  act(() => socket().send(status({ now_s: 4321 })));
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByLabelText("Set time")).toHaveTextContent("1:12:01");
  expect(screen.getByText("live")).toBeInTheDocument();
  expect(screen.getByRole("main")).toHaveAttribute("data-dimmed", "false");
});

test("a lost connection shows a danger banner and dims the last known state", async () => {
  vi.useFakeTimers();
  const { socket } = renderApp();
  act(() => socket().send(status()));
  act(() => vi.advanceTimersByTime(3100));
  expect(screen.getByRole("alert")).toHaveTextContent("Connection to the engine lost");
  expect(screen.getByRole("main")).toHaveAttribute("data-dimmed", "true");
  expect(screen.getByText("reconnecting")).toBeInTheDocument();
  // The last known track is still shown.
  expect(screen.getByText("house_124_am")).toBeInTheDocument();
});

test("an engine that cannot be reached at all says so", () => {
  vi.useFakeTimers();
  const { socket } = renderApp();
  act(() => socket().drop());
  expect(screen.getByRole("alert")).toHaveTextContent("Cannot reach the engine");
  expect(screen.getByText("offline")).toBeInTheDocument();
});

// RL-05: an engine that restarted has a new token; the page says so instead of "cannot reach".
test("an engine that refuses this page's key says to open the console again", async () => {
  const { socket } = renderApp(fakeClient({ checkKey: async () => "refused" }));
  act(() => socket().drop());
  expect(await screen.findByText(/did not accept this page's key/)).toBeInTheDocument();
});

test("a stalled engine shows a warning, not a lost connection", () => {
  let now = 0;
  vi.useFakeTimers();
  const { socket } = renderApp(fakeClient(), () => now);
  for (let i = 0; i < 3; i++) {
    act(() => socket().send(status({ now_s: 50 })));
    now += 1000;
    act(() => vi.advanceTimersByTime(1000));
  }
  act(() => socket().send(status({ now_s: 50 })));
  expect(screen.getByRole("alert")).toHaveTextContent("clock has stopped");
  expect(screen.getByText("stalled")).toBeInTheDocument();
});

// ADR 0044: a device the engine cannot open is named in the stalled warning.
test("a stalled engine whose output device will not open says why", () => {
  let now = 0;
  vi.useFakeTimers();
  const { socket } = renderApp(fakeClient(), () => now);
  const closed = status({
    now_s: 50,
    metrics: {
      ...status().metrics,
      device_rate_hz: null,
      device_error: "Sample rate 48000 Hz is not supported",
    },
  });
  for (let i = 0; i < 4; i++) {
    act(() => socket().send(closed));
    now += 1000;
    act(() => vi.advanceTimersByTime(1000));
  }
  expect(screen.getByRole("alert")).toHaveTextContent(
    "the output device cannot be opened (Sample rate 48000 Hz is not supported)",
  );
});

// The views are sheets over the show (SH-08): no health strip; the top bar's dot counts the
// faults and the Health sheet says what each one means.
test("the health dot and the Health sheet warn on faults", async () => {
  const { socket } = renderApp();
  act(() => socket().send(status({ metrics: { ...status().metrics, xruns: 2 } })));
  const dot = screen.getByRole("link", { name: "Engine health: 2 faults" });
  await userEvent.click(dot);
  const sheet = await screen.findByRole("dialog", { name: "Health" });
  const row = within(sheet).getByRole("row", { name: /^Underruns 2/ });
  expect(row).toHaveTextContent("The sound card ran out of audio");
  expect(within(sheet).getByText(/94 %/)).toBeInTheDocument();
  window.location.hash = "";
});

// The show is always under the sheets: start from the set log, go to the library.
test("views switch on the hash, and the library loads", async () => {
  window.location.hash = "#/log";
  const client = fakeClient({ getLibrary: async () => recordedLibrary });
  const { socket } = renderApp(client);
  act(() => socket().send(status()));
  expect(screen.getByRole("dialog", { name: "Set log" })).toBeInTheDocument();
  expect(screen.getByRole("link", { name: "Set log" })).toHaveAttribute("aria-current", "page");
  await userEvent.click(screen.getByRole("link", { name: /^Library/ }));
  expect(await screen.findByText(/4 playable tracks/)).toBeInTheDocument();
  expect(screen.getByRole("dialog", { name: "Library" })).toBeInTheDocument();
  expect(screen.getByRole("link", { name: /^Library/ })).toHaveAttribute("aria-current", "page");
  // The show is still there behind the sheet.
  expect(screen.getByRole("region", { name: "Now playing" })).toBeInTheDocument();
});

function SendButton({ kind }: { kind: "skip" }) {
  const { send, pending } = useCommand("Skip");
  return (
    <button type="button" disabled={pending} onClick={() => void send({ kind })}>
      send
    </button>
  );
}

test("commands toast their acknowledgement, accepted or refused", () => {
  expect(
    ackToast(
      "Skip",
      { request_id: "r", accepted: true, effective_at_s: 412.6, message: "skipping" },
      400,
    ),
  ).toEqual({
    title: "Skip",
    detail: "skipping · in 13 s, at 0:06:53",
    tone: "ok",
  });
  expect(
    ackToast(
      "Play next",
      {
        request_id: "r",
        accepted: false,
        effective_at_s: null,
        message: "already playing or played",
      },
      400,
    ),
  ).toEqual({
    title: "Play next: refused",
    detail: "already playing or played",
    tone: "warn",
  });
});

test("a command's result appears as a toast", async () => {
  let accepted = true;
  const client = fakeClient({
    sendCommand: async () => ({
      request_id: "r",
      accepted,
      effective_at_s: null,
      message: accepted ? "skipping" : "nothing playing",
    }),
  });
  const { StatusProvider } = await import("../api/hooks.tsx");
  const { ClientProvider } = await import("./deps.tsx");
  const { ToastProvider } = await import("./toasts.tsx");
  const store = new StatusStore({
    url: "x",
    createSocket: () => ({
      onopen: null,
      onmessage: null,
      onclose: null,
      onerror: null,
      close() {},
    }),
  });
  render(
    <StatusProvider store={store}>
      <ClientProvider client={client}>
        <ToastProvider>
          <SendButton kind="skip" />
        </ToastProvider>
      </ClientProvider>
    </StatusProvider>,
  );
  await userEvent.click(screen.getByRole("button", { name: "send" }));
  const log = screen.getByRole("log", { name: "Notifications" });
  expect(await within(log).findByText("skipping")).toBeInTheDocument();
  accepted = false;
  await userEvent.click(screen.getByRole("button", { name: "send" }));
  expect(await within(log).findByText("Skip: refused")).toBeInTheDocument();
  expect(within(log).getByText("nothing playing")).toBeInTheDocument();
});

function Broken(): never {
  throw new Error("bad data");
}

test("a broken view does not take the console down", () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  render(
    <ErrorBoundary>
      <Broken />
    </ErrorBoundary>,
  );
  expect(screen.getByRole("alert")).toHaveTextContent("This view failed: bad data");
});

test("the shell runs on the recorded set in mock mode", () => {
  vi.useFakeTimers();
  const store = new StatusStore({ url: "mock", createSocket: replaySocket(recordedSet) });
  render(<App store={store} client={replayClient(recordedSet, recordedLibrary)} />);
  act(() => vi.advanceTimersByTime(10));
  expect(screen.getByText("house_124_am")).toBeInTheDocument();
  act(() => vi.advanceTimersByTime(8000));
  // By then the recording has asked for drift_linear next: it shows as requested and next, on
  // the show's Next panel.
  expect(screen.getAllByText("drift_linear_122_126").length).toBeGreaterThan(0);
});

test("with nothing playing the Health sheet says idle, not alarming zeros", () => {
  window.location.hash = "#/health";
  const { socket } = renderApp();
  act(() =>
    socket().send(
      status({
        playing: null,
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
        },
      }),
    ),
  );
  const sheet = screen.getByRole("dialog", { name: "Health" });
  expect(within(sheet).getByText(/Idle: nothing is playing/)).toBeInTheDocument();
  expect(within(sheet).queryByText(/0 %/)).toBeNull();
});

test("a library analysed without the beat model is flagged", () => {
  const { socket } = renderApp();
  act(() =>
    socket().send(
      status({
        library: {
          folder: "/m",
          state: "ready",
          pending: null,
          message: null,
          without_beat_model: 12,
          pool: null,
          starts_after: null,
          starts_in_s: null,
          work: [],
          stems: null,
        },
      }),
    ),
  );
  expect(screen.getByRole("alert")).toHaveTextContent(
    "12 tracks were analysed without the beat model",
  );
});
