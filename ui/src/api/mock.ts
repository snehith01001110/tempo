// Mock mode (VITE_MOCK=1): the UI runs on a recorded status stream with no engine, for
// building screens and taking screenshots. Commands get the recorded acknowledgements.

import type { Entry } from "../test/recording.ts";
import type { Client, CommandKind } from "./client.ts";
import type { SocketLike } from "./status.ts";
import type { Ack } from "./types.gen.ts";

/** A socket that replays the recorded statuses at their recorded pace, in a loop. */
export function replaySocket(entries: Entry[], loopGapMs = 2000): (url: string) => SocketLike {
  const statuses = entries.flatMap((e) => ("status" in e ? [e] : []));
  return () => {
    const socket: SocketLike = {
      onopen: null,
      onmessage: null,
      onclose: null,
      onerror: null,
      close: () => {
        stopped = true;
        if (timer) clearTimeout(timer);
      },
    };
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let i = 0;
    const next = () => {
      if (stopped || statuses.length === 0) return;
      const entry = statuses[i];
      if (!entry) return;
      socket.onmessage?.(new MessageEvent("message", { data: JSON.stringify(entry.status) }));
      i = (i + 1) % statuses.length;
      const following = statuses[i];
      const wait = i === 0 || !following ? loopGapMs : following.t_ms - entry.t_ms;
      timer = setTimeout(next, Math.max(0, wait));
    };
    timer = setTimeout(() => {
      socket.onopen?.(new Event("open"));
      next();
    }, 0);
    return socket;
  };
}

/** A client that answers with the recorded acknowledgement of the same kind of command. */
export function replayClient(
  entries: Entry[],
  library: import("./types.gen.ts").LibraryView,
): Client {
  const acks = entries.flatMap((e) => ("command" in e ? [e] : []));
  return {
    async sendCommand(kind: CommandKind): Promise<Ack> {
      await new Promise((r) => setTimeout(r, 300));
      const match = acks.find((a) => a.command.kind === kind.kind && a.ack.accepted) ?? acks[0];
      return match
        ? { ...match.ack, request_id: `mock-${Date.now()}` }
        : { request_id: "mock", accepted: true, effective_at_s: null, message: "mock" };
    },
    async rate() {
      await new Promise((r) => setTimeout(r, 150));
      return { request_id: "mock", accepted: true, effective_at_s: null, message: "rated" };
    },
    async getLibrary() {
      return library;
    },
    async getSetLog() {
      return { session_id: "mock", transitions: [] };
    },
    async getLicences() {
      return "THIRD-PARTY NOTICES (mock mode: run the engine to see the real list)";
    },
    async getTrack(id) {
      const { recordedVisuals } = await import("../test/recording.ts");
      return recordedVisuals.tracks[id]?.detail ?? null;
    },
    async getWaveform(id) {
      const { recordedVisuals, fromBase64 } = await import("../test/recording.ts");
      const b64 = recordedVisuals.tracks[id]?.waveform;
      return b64 ? fromBase64(b64) : null;
    },
    async getTransition(id) {
      const { recordedVisuals } = await import("../test/recording.ts");
      const t = recordedVisuals.transitions;
      return t.planned[id] ?? t.running[id] ?? null;
    },
    async pickFolder() {
      return {
        accepted: false,
        cancelled: false,
        folder: null,
        message: "mock mode plays a recording; there is no engine to give a folder to",
      };
    },
    async stop() {
      return {
        accepted: false,
        cancelled: false,
        folder: null,
        message: "mock mode plays a recording",
      };
    },
    async play() {
      return {
        accepted: false,
        cancelled: false,
        folder: null,
        message: "mock mode plays a recording",
      };
    },
    async chooseFolder() {
      return {
        accepted: false,
        cancelled: false,
        folder: null,
        message: "mock mode plays a recording",
      };
    },
  };
}
