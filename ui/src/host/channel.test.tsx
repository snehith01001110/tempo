// The development build went blank (SH-01): under StrictMode an effect runs, is cleaned up and
// runs again, and a channel kept across that was closed and then posted to. These tests mount
// the console and the display under StrictMode with a BroadcastChannel that throws as the
// browser's does, and check that nothing posts to a closed channel.
import { act, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import { StatusProvider } from "../api/hooks.tsx";
import { StatusStore } from "../api/status.ts";
import { App } from "../app/App.tsx";
import { ClientProvider } from "../app/deps.tsx";
import { ToastProvider } from "../app/toasts.tsx";
import { Display } from "../display/Display.tsx";
import { FakeSocket } from "../test/fake-socket.ts";
import { fakeClient } from "../test/render-app.tsx";
import { openLink } from "./channel.ts";

class StrictChannel {
  static all: StrictChannel[] = [];
  static closedPosts = 0;
  closed = false;
  onmessage: ((e: MessageEvent) => void) | null = null;
  constructor(readonly name: string) {
    StrictChannel.all.push(this);
  }
  postMessage(data: unknown) {
    if (this.closed) {
      StrictChannel.closedPosts += 1;
      throw new DOMException("Failed to execute 'postMessage': Channel is closed");
    }
    for (const other of StrictChannel.all) {
      if (other !== this && !other.closed && other.name === this.name)
        other.onmessage?.(new MessageEvent("message", { data }));
    }
  }
  close() {
    this.closed = true;
  }
}

beforeEach(() => {
  StrictChannel.all = [];
  StrictChannel.closedPosts = 0;
  vi.stubGlobal("BroadcastChannel", StrictChannel);
});
afterEach(() => {
  vi.unstubAllGlobals();
  window.location.hash = "";
});

function store() {
  FakeSocket.reset();
  return new StatusStore({ url: "ws://test", createSocket: (u) => new FakeSocket(u) });
}

test("the console mounts under StrictMode and never posts to a closed channel", async () => {
  window.location.hash = "#/";
  render(
    <StrictMode>
      <App store={store()} client={fakeClient()} />
    </StrictMode>,
  );
  expect(await screen.findByRole("button", { name: "Open display" })).toBeInTheDocument();
  expect(StrictChannel.closedPosts).toBe(0);
  // One channel left open: the one the second run of the effect made.
  expect(StrictChannel.all.filter((c) => !c.closed)).toHaveLength(1);
});

test("the display mounts under StrictMode, answers the console and never posts to a closed channel", async () => {
  const st = store();
  const view = render(
    <StrictMode>
      <StatusProvider store={st}>
        <ClientProvider client={fakeClient()}>
          <ToastProvider>
            <Display />
          </ToastProvider>
        </ClientProvider>
      </StatusProvider>
    </StrictMode>,
  );
  expect(view.container.querySelector("[data-scene]")).not.toBeNull();
  const heard: string[] = [];
  const console = openLink((m) => heard.push(m.kind));
  act(() => console?.post({ kind: "ask" }));
  expect(heard).toEqual(["presence"]);
  console?.close();
  expect(StrictChannel.closedPosts).toBe(0);
});

test("a closed link ignores posts and messages", () => {
  const heard: string[] = [];
  const a = openLink((m) => heard.push(m.kind));
  const b = openLink(() => undefined);
  a?.close();
  a?.post({ kind: "ask" });
  b?.post({ kind: "identify" });
  expect(heard).toEqual([]);
  expect(StrictChannel.closedPosts).toBe(0);
});
