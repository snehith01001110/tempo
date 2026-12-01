// The engine's HTTP API (docs/api.md): commands and the library.
//
// - Every command gets a fresh request id and idempotency key. A retry (after 503, a network
//   error or a timeout) reuses the same key, so the engine applies the command at most once.
// - Keys live in the engine's memory only (ADR 0016), so a command is never retried once the
//   server's session id has changed.
// - A refused command (`accepted: false`) is a normal result with a reason, not an error.

import type { Ack, ApiCommand, LibraryView } from "./types.gen.ts";

/** A command without the fields the client fills in. */
export type CommandKind = ApiCommand extends infer C
  ? C extends ApiCommand
    ? Omit<C, "caller" | "request_id" | "idempotency_key">
    : never
  : never;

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

function isLibrary(x: unknown): x is LibraryView {
  if (typeof x !== "object" || x === null) return false;
  const l = x as Record<string, unknown>;
  return typeof l.session_id === "string" && Array.isArray(l.tracks);
}

const defaultSleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export interface Client {
  /** Sends a command; resolves with the acknowledgement, accepted or refused. */
  sendCommand(kind: CommandKind): Promise<Ack>;
  /** Every playable track. */
  getLibrary(): Promise<LibraryView>;
}

export function createClient(options: ClientOptions = {}): Client {
  const caller = options.caller ?? "operator-ui";
  const base = options.base ?? "";
  const timeoutMs = options.timeoutMs ?? 4000;
  const retries = options.retries ?? 3;
  const retryDelayMs = options.retryDelayMs ?? 250;
  const doFetch = options.fetch ?? ((input, init) => globalThis.fetch(input, init));
  const sleep = options.sleep ?? defaultSleep;
  const session = options.sessionId ?? (() => null);

  /** One attempt: the response, or the reason it is worth trying again. */
  async function attempt(
    path: string,
    init: RequestInit,
  ): Promise<Response | { retry: ApiErrorKind; detail: string }> {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeoutMs);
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

  async function request(path: string, init: RequestInit): Promise<unknown> {
    const startedIn = session();
    let last: { retry: ApiErrorKind; detail: string } = { retry: "unavailable", detail: "" };
    for (let n = 0; n <= retries; n++) {
      if (n > 0) {
        await sleep(retryDelayMs * 2 ** (n - 1));
        if (session() !== startedIn) {
          throw new ApiError(
            "session_changed",
            "The engine restarted; the command was not retried. Check the status before sending it again.",
          );
        }
      }
      const res = await attempt(path, init);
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
