// The engine's HTTP API (docs/api.md): commands and the library.
//
// - Every command gets a fresh request id and idempotency key. A retry (after 503, a network
//   error or a timeout) reuses the same key, so the engine applies the command at most once.
// - Keys live in the engine's memory only (ADR 0016), so a command is never retried once the
//   server's session id has changed.
// - A refused command (`accepted: false`) is a normal result with a reason, not an error.

import { type ShellBridge, shellBridge, shellPickFolder } from "../host/shell.ts";
import { withAuth } from "./token.ts";
import type {
  Ack,
  ApiCommand,
  FeedbackCommand,
  FolderAck,
  LibraryView,
  LicenceAck,
  LicenceView,
  SetLogView,
  TrackDetailView,
  TransitionDetailView,
} from "./types.gen.ts";

/** A command without the fields the client fills in. */
export type CommandKind = ApiCommand extends infer C
  ? C extends ApiCommand
    ? Omit<C, "caller" | "request_id" | "idempotency_key">
    : never
  : never;

/** A rating without the fields the client fills in. */
export type Rating = Omit<FeedbackCommand, "request_id" | "caller" | "rater" | "note"> & {
  note?: string | null;
};

/** Why a request failed. A refused command is not a failure; it is an `Ack`. */
export type ApiErrorKind =
  | "http" // the engine answered with an error status (bad request, …)
  | "unavailable" // 503 or no connection, after the retries
  | "timeout" // no answer in time, after the retries
  | "malformed" // the answer was not what the API documents
  | "session_changed"; // the engine restarted while retrying

export class ApiError extends Error {
  readonly kind: ApiErrorKind;
  /** HTTP status, when there was one. */
  readonly status: number | null;
  /** The engine's text, when there was one. */
  readonly detail: string;

  constructor(kind: ApiErrorKind, message: string, status: number | null = null, detail = "") {
    super(message);
    this.name = "ApiError";
    this.kind = kind;
    this.status = status;
    this.detail = detail;
  }
}

export interface ClientOptions {
  /** Recorded in the engine's command log. */
  caller?: string;
  /** Base URL; empty for the page's own origin. */
  base?: string;
  /** Per attempt. Longer than the engine's 2 s reply limit, so a 503 arrives before it. */
  timeoutMs?: number;
  /** Extra attempts after a 503, a network error or a timeout. */
  retries?: number;
  /** First retry delay; doubles each time. */
  retryDelayMs?: number;
  /** The engine session the caller currently sees (from the status stream). */
  sessionId?: () => string | null;
  fetch?: typeof fetch;
  /** Waits between retries (replaceable in tests). */
  sleep?: (ms: number) => Promise<void>;
  /** The app's bridge (RL-06): its native folder picker. Default: the page's, if any. */
  shell?: ShellBridge | null;
}

/**
 * A random id. `crypto.randomUUID` exists only in secure contexts (HTTPS, localhost); a
 * tablet reaching the engine over the LAN has neither, so fall back to `getRandomValues`.
 */
export function newId(): string {
  const c = globalThis.crypto;
  if (typeof c?.randomUUID === "function") return c.randomUUID();
  const bytes = new Uint8Array(16);
  c.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function isAck(x: unknown): x is Ack {
  if (typeof x !== "object" || x === null) return false;
  const a = x as Record<string, unknown>;
  return (
    typeof a.request_id === "string" &&
    typeof a.accepted === "boolean" &&
    typeof a.message === "string" &&
    (a.effective_at_s === null || typeof a.effective_at_s === "number")
  );
}

function isFolderAck(x: unknown): x is FolderAck {
  if (typeof x !== "object" || x === null) return false;
  const a = x as Record<string, unknown>;
  return (
    typeof a.accepted === "boolean" &&
    typeof a.cancelled === "boolean" &&
    typeof a.message === "string"
  );
}

function isLicenceView(x: unknown): x is LicenceView {
  if (typeof x !== "object" || x === null) return false;
  const v = x as Record<string, unknown>;
  return typeof v.checked === "boolean" && typeof v.state === "string";
}

function isLicenceAck(x: unknown): x is LicenceAck {
  if (typeof x !== "object" || x === null) return false;
  const a = x as Record<string, unknown>;
  return (
    typeof a.accepted === "boolean" && typeof a.message === "string" && isLicenceView(a.licence)
  );
}

function isLibrary(x: unknown): x is LibraryView {
  if (typeof x !== "object" || x === null) return false;
  const l = x as Record<string, unknown>;
  return typeof l.session_id === "string" && Array.isArray(l.tracks);
}

const defaultSleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export interface Client {
  /** Sends a command; resolves with the acknowledgement, accepted or refused. */
  sendCommand(kind: CommandKind): Promise<Ack>;
  /** Rates a transition (ADR 0027); resolves with the acknowledgement, accepted or refused. */
  rate(rating: Rating): Promise<Ack>;
  /** Every playable track. */
  getLibrary(): Promise<LibraryView>;
  /** A track's detail (ADR 0028); null when the set does not have it. */
  getTrack(id: string): Promise<TrackDetailView | null>;
  /** A track's waveform bytes; null before it has been made. */
  getWaveform(id: string, key: string): Promise<ArrayBuffer | null>;
  /** A track's stems' waveform bytes (ST-04, the same layout); null before they are ready. */
  getStemWaveform(id: string, key: string): Promise<ArrayBuffer | null>;
  /** A transition's detail (HU-05); null when it is no longer kept. */
  getTransition(id: string): Promise<TransitionDetailView | null>;
  /** This set's played transitions, newest first (HU-20). */
  getSetLog(): Promise<SetLogView>;
  /** The third-party notices, plain text (RL-03). */
  getLicences(): Promise<string>;
  /** Where the product licence stands (RL-08); `checked: false` in a build without the check. */
  getLicence(): Promise<LicenceView>;
  /** Hands a licence file's text to the engine, which stores it only if it verifies. */
  addLicence(text: string): Promise<LicenceAck>;
  /**
   * Opens the folder picker on the engine's Mac and waits (as long as the person needs) for a
   * folder; the engine then analyses and plays it. A closed picker is `cancelled`, not an error.
   */
  pickFolder(): Promise<FolderAck>;
  /** Plays the music in a folder on the engine's machine, by path. */
  chooseFolder(folder: string): Promise<FolderAck>;
  /** Stops the music; the engine keeps running. */
  stop(): Promise<FolderAck>;
  /** Plays the current folder again: resumed where it stopped, or from the start. */
  play(resume: boolean): Promise<FolderAck>;
  /**
   * Whether the engine accepts this page's API token (RL-05): `refused` when it answers 401,
   * as a restarted engine with a new token does; `unreachable` when it does not answer.
   */
  checkKey?(): Promise<"ok" | "refused" | "unreachable">;
}

/** The picker waits for a person; never time it out or send it twice. */
const PICKER_TIMEOUT_MS = 60 * 60 * 1000;

export function createClient(options: ClientOptions = {}): Client {
  const caller = options.caller ?? "operator-ui";
  const base = options.base ?? "";
  const timeoutMs = options.timeoutMs ?? 4000;
  const retries = options.retries ?? 3;
  const retryDelayMs = options.retryDelayMs ?? 250;
  // The engine's token rides on every request (RL-05, `token.ts`).
  const doFetch = options.fetch ?? ((input, init) => globalThis.fetch(input, withAuth(init)));
  const sleep = options.sleep ?? defaultSleep;
  const session = options.sessionId ?? (() => null);
  const shell = options.shell === undefined ? shellBridge() : options.shell;

  /** Plays the music in a folder, by path. */
  async function chooseFolder(folder: string): Promise<FolderAck> {
    const body = await request("/v1/library/folder", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ folder }),
    });
    if (!isFolderAck(body)) {
      throw new ApiError(
        "malformed",
        "The engine's answer was not understood.",
        200,
        JSON.stringify(body),
      );
    }
    return body;
  }

  /** One attempt: the response, or the reason it is worth trying again. */
  async function attempt(
    path: string,
    init: RequestInit,
    limitMs: number,
  ): Promise<Response | { retry: ApiErrorKind; detail: string }> {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), limitMs);
    try {
      const res = await doFetch(`${base}${path}`, { ...init, signal: controller.signal });
      if (res.status === 503) return { retry: "unavailable", detail: await res.text() };
      return res;
    } catch (err) {
      if (controller.signal.aborted) return { retry: "timeout", detail: "" };
      return { retry: "unavailable", detail: err instanceof Error ? err.message : String(err) };
    } finally {
      clearTimeout(timer);
    }
  }

  async function request(
    path: string,
    init: RequestInit,
    limits: { timeoutMs?: number; retries?: number } = {},
  ): Promise<unknown> {
    const startedIn = session();
    const tries = limits.retries ?? retries;
    let last: { retry: ApiErrorKind; detail: string } = { retry: "unavailable", detail: "" };
    for (let n = 0; n <= tries; n++) {
      if (n > 0) {
        await sleep(retryDelayMs * 2 ** (n - 1));
        if (session() !== startedIn) {
          throw new ApiError(
            "session_changed",
            "The engine restarted; the command was not retried. Check the status before sending it again.",
          );
        }
      }
      const res = await attempt(path, init, limits.timeoutMs ?? timeoutMs);
      if (!(res instanceof Response)) {
        last = res;
        continue;
      }
      const text = await res.text();
      if (!res.ok) {
        throw new ApiError(
          "http",
          `The engine refused the request (HTTP ${res.status}).`,
          res.status,
          text,
        );
      }
      try {
        return JSON.parse(text);
      } catch {
        throw new ApiError("malformed", "The engine's answer was not JSON.", res.status, text);
      }
    }
    const message =
      last.retry === "timeout"
        ? "The engine did not answer in time."
        : "The engine is unavailable.";
    throw new ApiError(last.retry, message, null, last.detail);
  }

  return {
    async sendCommand(kind) {
      const command = {
        ...kind,
        caller,
        request_id: newId(),
        idempotency_key: newId(),
      } as ApiCommand;
      const body = await request("/v1/commands", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(command),
      });
      if (!isAck(body)) {
        throw new ApiError(
          "malformed",
          "The engine's acknowledgement was not understood.",
          200,
          JSON.stringify(body),
        );
      }
      return body;
    },

    async rate(rating) {
      const command: FeedbackCommand = {
        ...rating,
        note: rating.note ?? null,
        rater: { kind: "host" },
        caller,
        request_id: newId(),
      };
      // A rating replaces the previous one, so sending it twice is harmless.
      const body = await request("/v1/feedback", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(command),
      });
      if (!isAck(body)) {
        throw new ApiError(
          "malformed",
          "The engine's acknowledgement was not understood.",
          200,
          JSON.stringify(body),
        );
      }
      return body;
    },

    async getTrack(id) {
      const res = await doFetch(`${base}/v1/tracks/${encodeURIComponent(id)}`);
      if (res.status === 404) return null;
      if (!res.ok) throw new ApiError("http", `HTTP ${res.status}`, res.status);
      return (await res.json()) as TrackDetailView;
    },

    async getWaveform(id, key) {
      const res = await doFetch(
        `${base}/v1/tracks/${encodeURIComponent(id)}/waveform?v=${encodeURIComponent(key)}`,
      );
      if (res.status === 404) return null;
      if (!res.ok) throw new ApiError("http", `HTTP ${res.status}`, res.status);
      return await res.arrayBuffer();
    },

    async getStemWaveform(id, key) {
      const res = await doFetch(
        `${base}/v1/tracks/${encodeURIComponent(id)}/stems/waveform?v=${encodeURIComponent(key)}`,
      );
      if (res.status === 404) return null;
      if (!res.ok) throw new ApiError("http", `HTTP ${res.status}`, res.status);
      return await res.arrayBuffer();
    },

    async getTransition(id) {
      const res = await doFetch(`${base}/v1/transitions/${encodeURIComponent(id)}`);
      if (res.status === 404) return null;
      if (!res.ok) throw new ApiError("http", `HTTP ${res.status}`, res.status);
      return (await res.json()) as TransitionDetailView;
    },

    async getSetLog() {
      const res = await doFetch(`${base}/v1/transitions`);
      if (!res.ok) throw new ApiError("http", `HTTP ${res.status}`, res.status);
      return (await res.json()) as SetLogView;
    },

    async getLicences() {
      const res = await doFetch(`${base}/v1/licenses`);
      if (!res.ok) throw new ApiError("http", `HTTP ${res.status}`, res.status);
      return await res.text();
    },

    async getLicence() {
      const body = await request("/v1/licence", { method: "GET" });
      if (!isLicenceView(body)) {
        throw new ApiError(
          "malformed",
          "The licence was not understood.",
          200,
          JSON.stringify(body),
        );
      }
      return body;
    },

    async addLicence(text) {
      // Adding the same file twice is harmless, so a retry is too.
      const body = await request("/v1/licence", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ text }),
      });
      if (!isLicenceAck(body)) {
        throw new ApiError(
          "malformed",
          "The engine's answer was not understood.",
          200,
          JSON.stringify(body),
        );
      }
      return body;
    },

    async pickFolder() {
      // Inside the app its own open panel asks (ADR 0040); the folder then goes by path.
      if (shell) {
        let folder: string | null;
        try {
          folder = await shellPickFolder(shell);
        } catch (err) {
          throw new ApiError("unavailable", `The folder picker did not open: ${String(err)}`);
        }
        if (folder === null) {
          return { accepted: false, cancelled: true, folder: null, message: "no folder chosen" };
        }
        return chooseFolder(folder);
      }
      const body = await request(
        "/v1/library/pick",
        { method: "POST" },
        { timeoutMs: PICKER_TIMEOUT_MS, retries: 0 },
      );
      if (!isFolderAck(body)) {
        throw new ApiError(
          "malformed",
          "The engine's answer was not understood.",
          200,
          JSON.stringify(body),
        );
      }
      return body;
    },

    chooseFolder,

    async stop() {
      const body = await request("/v1/stop", { method: "POST" });
      if (!isFolderAck(body)) {
        throw new ApiError(
          "malformed",
          "The engine's answer was not understood.",
          200,
          JSON.stringify(body),
        );
      }
      return body;
    },

    async play(resume) {
      const body = await request("/v1/play", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ resume }),
      });
      if (!isFolderAck(body)) {
        throw new ApiError(
          "malformed",
          "The engine's answer was not understood.",
          200,
          JSON.stringify(body),
        );
      }
      return body;
    },

    async checkKey() {
      try {
        const res = await doFetch(`${base}/v1/status`, { method: "GET" });
        return res.status === 401 ? "refused" : "ok";
      } catch {
        return "unreachable";
      }
    },
    async getLibrary() {
      const body = await request("/v1/library", { method: "GET" });
      if (!isLibrary(body)) {
        throw new ApiError(
          "malformed",
          "The library was not understood.",
          200,
          JSON.stringify(body),
        );
      }
      return body;
    },
  };
}
