// Mock mode (VITE_MOCK=1): the UI runs on a recorded status stream with no engine, for
// building screens and taking screenshots. Commands get the recorded acknowledgements.

import type { Entry } from "../test/recording.ts";
import type { Client, CommandKind } from "./client.ts";
import type { SocketLike } from "./status.ts";
import type { Ack, SetLogEntry, TransitionView } from "./types.gen.ts";

const NO_PARTS: SetLogEntry["parts"] = {
  technique: 0,
  key: 0,
  moment: 0,
  overlap: 0,
  level: 0,
  predicted_hole: 0,
  predicted_jump: 0,
  predicted_gates: 0,
  tempo: 0,
  energy: 0,
  variety: 0,
  link: 0,
};

/**
 * The set log a recording implies: every transition that finished in it, newest first, with
 * its last rating, and its cost and parts where the recording kept its detail. Nothing was
 * measured in the recording: those say so. For mock mode and the frozen frames (SH-08).
 */
export function recordedSetLog(
  entries: Entry[],
  details: Record<string, import("./types.gen.ts").TransitionDetailView> = {},
): SetLogEntry[] {
  const done = new Map<string, TransitionView>();
  for (const e of entries) {
    if (!("status" in e)) continue;
    const t = e.status.last_transition;
    if (t) done.set(t.id, t);
  }
  return [...done.values()]
    .sort((a, b) => b.start_s - a.start_s)
    .map((t) => {
      const d = details[t.id];
      return {
        id: t.id,
        start_s: t.start_s,
        from: t.from,
        to: t.to,
        template: t.template,
        cause: d?.cause ?? "planned",
        cost: d?.cost ?? 0,
        parts: d?.parts ?? NO_PARTS,
        predicted: null,
        rating: t.rating,
        measured: d?.measured ?? null,
        style: d?.style ?? null,
        link: t.link,
      };
    });
}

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
      const { recordedVisuals } = await import("../test/recording.ts");
      return {
        session_id: "mock",
        transitions: recordedSetLog(entries, recordedVisuals.transitions.running),
      };
    },
    async getLicences() {
      return "THIRD-PARTY NOTICES (mock mode: run the engine to see the real list)";
    },
    // A build without the licence check, as every build is by default (RL-08).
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
      };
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
      };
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
    async getStemWaveform() {
      // The recorded set has no stems (`songs.json` holds a song that has, for the look book).
      return null;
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
