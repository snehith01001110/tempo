import { act, render } from "@testing-library/react";
import { FakeSocket } from "../test/fake-socket.ts";
import { status, track } from "../test/status.ts";
import { StatusProvider, useClock, useStatus } from "./hooks.tsx";
import { Clock, eventsUrl, type StatusState, StatusStore } from "./status.ts";

let now = 0;

function makeStore(over: Partial<ConstructorParameters<typeof StatusStore>[0]> = {}) {
  return new StatusStore({
    url: "ws://test/v1/events",
    createSocket: (url) => new FakeSocket(url),
    now: () => now,
    random: () => 1, // no jitter: the longest delay of each step
    ...over,
  });
}

/** Advances fake timers and the store's clock together. */
function advance(ms: number) {
  now += ms;
  vi.advanceTimersByTime(ms);
}

beforeEach(() => {
  vi.useFakeTimers();
  FakeSocket.reset();
  now = 0;
});
afterEach(() => {
  vi.useRealTimers();
});

test("the events URL follows the page", () => {
  expect(eventsUrl({ protocol: "http:", host: "127.0.0.1:7878" })).toBe(
    "ws://127.0.0.1:7878/v1/events",
  );
  expect(eventsUrl({ protocol: "https:", host: "dj.local" })).toBe("wss://dj.local/v1/events");
});

test("connecting, then live on the first status", () => {
  const store = makeStore();
  store.start();
  expect(store.getSnapshot().connection).toBe("connecting");
  FakeSocket.last.open();
  FakeSocket.last.send(status());
  const s = store.getSnapshot();
  expect(s.connection).toBe("live");
  expect(s.status?.playing?.track.name).toBe("house_124_am");
  expect(s.receivedAt).toBe(0);
  store.stop();
});

test("ignores messages that are not a status", () => {
  const store = makeStore();
  store.start();
  FakeSocket.last.send("not json");
  FakeSocket.last.send({ hello: 1 });
  expect(store.getSnapshot().status).toBeNull();
  store.stop();
});

test("the status before the first publish has no track and is not a stall", () => {
  const store = makeStore();
  store.start();
  const waiting = status({ playing: null, now_s: 0 });
  for (let i = 0; i < 4; i++) {
    FakeSocket.last.send(waiting);
    advance(1000);
  }
  expect(store.getSnapshot().connection).toBe("live");
  expect(store.getSnapshot().status?.playing).toBeNull();
  store.stop();
});

test("silence means stale: the socket is closed and a new one opened after backoff", () => {
  const store = makeStore({ backoffBaseMs: 500 });
  store.start();
  const first = FakeSocket.last;
  first.open();
  first.send(status());
  advance(2900);
  expect(store.getSnapshot().connection).toBe("live");
  advance(200);
  expect(store.getSnapshot().connection).toBe("stale");
  expect(first.closed).toBe(true);
  expect(FakeSocket.all).toHaveLength(1);
  advance(500);
  expect(FakeSocket.all).toHaveLength(2);
  // The last status is kept for the UI to show dimmed.
  expect(store.getSnapshot().status?.now_s).toBe(10);
  store.stop();
});

test("reconnects back off, double, cap and reset after a message", () => {
  const store = makeStore({ backoffBaseMs: 500, backoffMaxMs: 4000 });
  expect([0, 1, 2, 3, 4, 5].map((n) => store.backoff(n))).toEqual([
    500, 1000, 2000, 4000, 4000, 4000,
  ]);
  const jittered = makeStore({ random: () => 0 });
  expect(jittered.backoff(0)).toBe(250);

  store.start();
  const opened = () => FakeSocket.all.length;
  FakeSocket.last.drop();
  expect(store.getSnapshot().connection).toBe("offline");
  advance(499);
  expect(opened()).toBe(1);
  advance(1);
  expect(opened()).toBe(2);
  FakeSocket.last.drop();
  advance(999);
  expect(opened()).toBe(2);
  advance(1);
  expect(opened()).toBe(3);
  // A status resets the schedule.
  FakeSocket.last.open();
  FakeSocket.last.send(status());
  FakeSocket.last.drop();
  advance(500);
  expect(opened()).toBe(4);
  store.stop();
});

test("a frozen clock with messages arriving is a stall, not a lost connection", () => {
  const store = makeStore();
  store.start();
  const socket = FakeSocket.last;
  socket.open();
  socket.send(status({ now_s: 10 }));
  // Heartbeats repeat the same status every second.
  advance(1000);
  socket.send(status({ now_s: 10 }));
  expect(store.getSnapshot().connection).toBe("live");
  advance(1000);
  socket.send(status({ now_s: 10 }));
  expect(store.getSnapshot().connection).toBe("stalled");
  advance(1000);
  socket.send(status({ now_s: 10 }));
  expect(store.getSnapshot().connection).toBe("stalled");
  expect(FakeSocket.all).toHaveLength(1); // no reconnect
  socket.send(status({ now_s: 10.1 }));
  expect(store.getSnapshot().connection).toBe("live");
  store.stop();
});

test("a new session id is announced, and the clock starts over without a stall", () => {
  const store = makeStore();
  const seen: string[] = [];
  store.onSessionChange((id) => seen.push(id));
  store.start();
  FakeSocket.last.send(status({ session_id: "a", now_s: 500 }));
  expect(store.getSnapshot().sessionEpoch).toBe(0);
  advance(1900);
  FakeSocket.last.send(status({ session_id: "b", now_s: 0 }));
  expect(seen).toEqual(["b"]);
  expect(store.getSnapshot().sessionEpoch).toBe(1);
  expect(store.getSnapshot().connection).toBe("live");
  store.stop();
});

const renders = { count: 0 };

function TrackName() {
  renders.count += 1;
  const name = useStatus((s) => s.status?.playing?.track.name ?? null);
  return <span>{name}</span>;
}

test("a component re-renders only when its slice changes", () => {
  const store = makeStore();
  renders.count = 0;
  const view = render(
    <StatusProvider store={store}>
      <TrackName />
    </StatusProvider>,
  );
  const socket = FakeSocket.last;
  act(() => socket.send(status({ now_s: 1 })));
  const afterFirst = renders.count;
  expect(view.container.textContent).toBe("house_124_am");
  act(() => {
    for (let i = 2; i < 12; i++) socket.send(status({ now_s: i }));
  });
  expect(renders.count).toBe(afterFirst);
  const next = { track: track("next"), position_s: 0, duration_s: 60, rate: 1 };
  act(() => socket.send(status({ now_s: 13, playing: next })));
  expect(renders.count).toBe(afterFirst + 1);
  expect(view.container.textContent).toBe("next");
  view.unmount();
});

describe("clock", () => {
  /** A state whose status says: set clock `now_s`, track `id` at `position_s`. */
  const at = (
    now_s: number,
    position_s: number | null,
    over: { id?: string; receivedAt?: number; session_id?: string; duration_s?: number } = {},
    connection: StatusState["connection"] = "live",
  ): StatusState => ({
    connection,
    status: status({
      session_id: over.session_id ?? "s-1",
      now_s,
      playing: {
        track: track(over.id ?? "a"),
        position_s,
        duration_s: over.duration_s ?? 30,
        rate: 1,
      },
    }),
    receivedAt: over.receivedAt ?? 1000,
    sessionEpoch: 0,
  });

  test("advances from the last message while live, up to a limit", () => {
    const clock = new Clock(1.5);
    expect(clock.read(at(10, 20), 1000)).toEqual({ now_s: 10, position_s: 20 });
    expect(clock.read(at(10, 20), 1400)).toEqual({ now_s: 10.4, position_s: 20.4 });
    expect(clock.read(at(10, 20), 9000)).toEqual({ now_s: 11.5, position_s: 21.5 });
  });

  test("stops while stalled or disconnected", () => {
    for (const connection of ["stalled", "stale", "offline"] as const) {
      const clock = new Clock();
      expect(clock.read(at(10, 20, {}, connection), 3000)).toEqual({ now_s: 10, position_s: 20 });
    }
  });

  test("never runs backwards for the same track; restarts for a new one", () => {
    const clock = new Clock();
    expect(clock.read(at(10, 20), 1800).position_s).toBeCloseTo(20.8);
    // The next message says 20.6: the track plays slower than real time while stretched.
    const behind = at(10.6, 20.6, { receivedAt: 1900 });
    expect(clock.read(behind, 1900).position_s).toBeCloseTo(20.8);
    expect(clock.read(behind, 2300).position_s).toBeCloseTo(21.0);
    const next = at(11.5, 0.2, { id: "b", receivedAt: 2400, duration_s: 60 });
    expect(clock.read(next, 2400).position_s).toBeCloseTo(0.2);
  });

  test("a new session starts the set clock again", () => {
    const clock = new Clock();
    expect(clock.read(at(10, 20), 1000).now_s).toBe(10);
    expect(clock.read(at(0.3, 0.3, { session_id: "s-2" }), 1000).now_s).toBe(0.3);
  });

  test("an unknown position stays unknown, and a position never passes the end", () => {
    expect(new Clock().read(at(10, null), 1500).position_s).toBeNull();
    expect(new Clock().read(at(10, 29.9), 2500).position_s).toBe(30);
  });

  test("nothing to show before the first status", () => {
    const empty: StatusState = {
      connection: "connecting",
      status: null,
      receivedAt: null,
      sessionEpoch: 0,
    };
    expect(new Clock().read(empty, 0)).toEqual({ now_s: null, position_s: null });
  });
});

function ClockText() {
  const { now_s } = useClock();
  return <span>{now_s === null ? "-" : now_s.toFixed(1)}</span>;
}

test("the clock hook ticks while visible and pauses while hidden", () => {
  const perf = vi.spyOn(performance, "now").mockImplementation(() => now);
  const store = makeStore();
  const view = render(
    <StatusProvider store={store}>
      <ClockText />
    </StatusProvider>,
  );
  act(() => FakeSocket.last.send(status({ now_s: 10 })));
  expect(view.container.textContent).toBe("10.0");
  act(() => advance(500));
  expect(view.container.textContent).toBe("10.5");

  let visibility: DocumentVisibilityState = "hidden";
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => visibility });
  act(() => document.dispatchEvent(new Event("visibilitychange")));
  act(() => advance(300));
  expect(view.container.textContent).toBe("10.5");

  visibility = "visible";
  act(() => document.dispatchEvent(new Event("visibilitychange")));
  act(() => advance(100));
  expect(view.container.textContent).toBe("10.9");
  view.unmount();
  perf.mockRestore();
  Reflect.deleteProperty(document, "visibilityState");
});
