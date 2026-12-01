// Renders the whole app against a fake socket and a scripted client.
import { render } from "@testing-library/react";
import type { Client } from "../api/client.ts";
import { StatusStore } from "../api/status.ts";
import type { Ack, LibraryView } from "../api/types.gen.ts";
import { App } from "../app/App.tsx";
import { FakeSocket } from "./fake-socket.ts";

export const fakeClient = (over: Partial<Client> = {}): Client & { sent: unknown[] } => {
  const sent: unknown[] = [];
  return {
    sent,
    async sendCommand(kind) {
      sent.push(kind);
      return { request_id: "r", accepted: true, effective_at_s: null, message: "ok" } satisfies Ack;
    },
    async getLibrary() {
      return { session_id: "s-1", tracks: [] } satisfies LibraryView;
    },
    ...over,
  };
};

export function renderApp(
  client: Client = fakeClient(),
  now: () => number = () => performance.now(),
) {
  FakeSocket.reset();
  const store = new StatusStore({
    url: "ws://test",
    createSocket: (u) => new FakeSocket(u),
    now,
    random: () => 1,
  });
  const view = render(<App store={store} client={client} />);
  return { ...view, store, socket: () => FakeSocket.last };
}
