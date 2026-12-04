// Renders the whole app against a fake socket and a scripted client.
import { render } from "@testing-library/react";
import type { Client } from "../api/client.ts";
import { StatusStore } from "../api/status.ts";
import type { Ack, LibraryView, LicenceAck, LicenceView } from "../api/types.gen.ts";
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
    async rate(rating) {
      sent.push({ rate: rating });
      return {
        request_id: "r",
        accepted: true,
        effective_at_s: null,
        message: "rated",
      } satisfies Ack;
    },
    async getTrack() {
      return null;
    },
    async getWaveform() {
      return null;
    },
    async getStemWaveform() {
      return null;
    },
    async getTransition() {
      return null;
    },
    async getSetLog() {
      return { session_id: "s-1", transitions: [] };
    },
    async getLicences() {
      return "THIRD-PARTY NOTICES\n\nreact 19.3.1\n  Licence: MIT";
    },
    async getLicence() {
      return {
        checked: false,
        state: "off",
        licensee: null,
        id: null,
        major: null,
        expires: null,
        trial_days_left: null,
        problem: null,
      } satisfies LicenceView;
    },
    async addLicence() {
      return {
        accepted: false,
        message: "this build does not check a licence: nothing to add",
        licence: {
          checked: false,
          state: "off",
          licensee: null,
          id: null,
          major: null,
          expires: null,
          trial_days_left: null,
          problem: null,
        },
      } satisfies LicenceAck;
    },
    async getLibrary() {
      return {
        session_id: "s-1",
        folder: null,
        tracks: [],
        letter_key_codes: false,
        personal_build: false,
      } satisfies LibraryView;
    },
    async pickFolder() {
      sent.push("pick");
      return {
        accepted: true,
        cancelled: false,
        folder: "/Users/dj/Music/set",
        message: "analysing; the set starts when it is done",
      };
    },
    async stop() {
      sent.push("stop");
      return {
        accepted: true,
        cancelled: false,
        folder: "/Users/dj/Music/set",
        message: "stopped; resume continues where it stopped",
      };
    },
    async play(resume) {
      sent.push(resume ? "resume" : "play");
      return {
        accepted: true,
        cancelled: false,
        folder: "/Users/dj/Music/set",
        message: "analysing; the set starts when it is done",
      };
    },
    async chooseFolder(folder) {
      sent.push({ folder });
      return { accepted: true, cancelled: false, folder, message: "analysing" };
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
