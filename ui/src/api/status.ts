// The live status from `GET /v1/events` (docs/api.md), as a store React reads with
// `useSyncExternalStore`.
//
// The engine sends the status on connect, on every change (at most ten a second), and again
// after a second without a change (a heartbeat). So:
//
// - no message for `staleMs` (3 s): the connection is gone → `stale`, close and reconnect;
// - messages arriving with `now_s` standing still for `stallMs` (2 s): the engine is reachable
//   but not advancing (a lost output device) → `stalled`, keep the connection;
// - the socket closed or could not open → `offline`, reconnect with capped backoff and jitter.

import { withToken } from "./token.ts";
import type { StatusView } from "./types.gen.ts";

export type Connection = "connecting" | "live" | "stalled" | "stale" | "offline";

export interface StatusState {
  readonly connection: Connection;
  /** The latest status, kept (and shown dimmed) while the connection is down. */
  readonly status: StatusView | null;
  /** `performance.now()` when `status` arrived. */
  readonly receivedAt: number | null;
  /** Counts engine sessions seen; changes when the engine restarts. */
  readonly sessionEpoch: number;
}

/** The parts of `WebSocket` the store uses (a fake in tests). */
export interface SocketLike {
  onopen: ((ev: Event) => void) | null;
  onmessage: ((ev: MessageEvent) => void) | null;
  onclose: ((ev: CloseEvent) => void) | null;
  onerror: ((ev: Event) => void) | null;
  close(): void;
}

export interface StatusStoreOptions {
  url: string;
  createSocket?: (url: string) => SocketLike;
  now?: () => number;
  random?: () => number;
  staleMs?: number;
  stallMs?: number;
  backoffBaseMs?: number;
  backoffMaxMs?: number;
}

/** The events URL on the page's own origin, with the API token (a WebSocket has no headers). */
export function eventsUrl(loc: Pick<Location, "protocol" | "host"> = window.location): string {
  return withToken(`${loc.protocol === "https:" ? "wss:" : "ws:"}//${loc.host}/v1/events`);
}

function isStatus(x: unknown): x is StatusView {
  if (typeof x !== "object" || x === null) return false;
  const s = x as Record<string, unknown>;
  return (
    typeof s.session_id === "string" &&
    typeof s.now_s === "number" &&
    typeof s.revision === "number" &&
    Array.isArray(s.upcoming) &&
    Array.isArray(s.requests) &&
    typeof s.metrics === "object" &&
    s.metrics !== null
  );
}

export class StatusStore {
  private state: StatusState = {
    connection: "connecting",
    status: null,
    receivedAt: null,
    sessionEpoch: 0,
  };
  private readonly listeners = new Set<() => void>();
  private readonly sessionListeners = new Set<(sessionId: string) => void>();
  private socket: SocketLike | null = null;
  private staleTimer: ReturnType<typeof setTimeout> | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private attempts = 0;
  private stopped = true;
  /** When `now_s` last moved. */
  private advancedAt = 0;
  private readonly opts: Required<StatusStoreOptions>;

  constructor(options: StatusStoreOptions) {
    this.opts = {
      createSocket: (url) => new WebSocket(url),
      now: () => performance.now(),
      random: Math.random,
      staleMs: 3000,
      stallMs: 2000,
      backoffBaseMs: 500,
      backoffMaxMs: 10_000,
      ...options,
    };
  }

  /** For `useSyncExternalStore`. */
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** For `useSyncExternalStore`: a new object only when something changed. */
  getSnapshot = (): StatusState => this.state;

  /** Called with the new session id whenever the engine restarts. */
  onSessionChange(listener: (sessionId: string) => void): () => void {
    this.sessionListeners.add(listener);
    return () => this.sessionListeners.delete(listener);
  }

  start(): void {
    if (!this.stopped) return;
    this.stopped = false;
    this.connect();
  }

  stop(): void {
    this.stopped = true;
    this.clearTimers();
    this.closeSocket();
  }

  /** Milliseconds before reconnect attempt `n` (0-based): doubling, capped, with jitter. */
  backoff(n: number): number {
    const capped = Math.min(this.opts.backoffMaxMs, this.opts.backoffBaseMs * 2 ** n);
    return Math.round(capped * (0.5 + 0.5 * this.opts.random()));
  }

  private set(patch: Partial<StatusState>): void {
    const next = { ...this.state, ...patch };
    const same = (Object.keys(patch) as Array<keyof StatusState>).every(
      (k) => next[k] === this.state[k],
    );
    if (same) return;
    this.state = next;
    for (const l of this.listeners) l();
  }

  private connect(): void {
    if (this.stopped) return;
    this.closeSocket();
    this.set({ connection: this.state.status ? this.state.connection : "connecting" });
    let socket: SocketLike;
    try {
      socket = this.opts.createSocket(this.opts.url);
    } catch {
      this.lost("offline");
      return;
    }
    this.socket = socket;
    socket.onopen = () => this.armStale();
    socket.onmessage = (ev) => this.receive(ev.data);
    socket.onerror = () => {
      // A close follows; handled there.
    };
    socket.onclose = () => {
      if (this.socket === socket) this.lost("offline");
    };
  }

  private receive(data: unknown): void {
    let parsed: unknown;
    try {
      parsed = typeof data === "string" ? JSON.parse(data) : null;
    } catch {
      return;
    }
    if (!isStatus(parsed)) return;
    const at = this.opts.now();
    const prev = this.state.status;
    this.attempts = 0;
    this.armStale();
    let sessionEpoch = this.state.sessionEpoch;
    const newSession = prev !== null && prev.session_id !== parsed.session_id;
    if (prev === null || newSession) {
      if (newSession) sessionEpoch += 1;
      this.advancedAt = at;
    } else if (parsed.now_s !== prev.now_s) {
      this.advancedAt = at;
    }
    // Before the first publish the engine sends no track; nothing is expected to advance yet.
    const waiting = parsed.playing === null;
    const stalled = !waiting && at - this.advancedAt >= this.opts.stallMs;
    this.set({
      status: parsed,
      receivedAt: at,
      sessionEpoch,
      connection: stalled ? "stalled" : "live",
    });
    if (newSession) for (const l of this.sessionListeners) l(parsed.session_id);
  }

  private armStale(): void {
    if (this.staleTimer !== null) clearTimeout(this.staleTimer);
    this.staleTimer = setTimeout(() => this.lost("stale"), this.opts.staleMs);
  }

  private lost(connection: "stale" | "offline"): void {
    this.closeSocket();
    if (this.stopped) return;
    this.set({ connection });
    if (this.staleTimer !== null) clearTimeout(this.staleTimer);
    this.staleTimer = null;
    if (this.reconnectTimer !== null) clearTimeout(this.reconnectTimer);
    const delay = this.backoff(this.attempts);
    this.attempts += 1;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this.connect();
    }, delay);
  }

  private closeSocket(): void {
    const s = this.socket;
    this.socket = null;
    if (!s) return;
    s.onopen = null;
    s.onmessage = null;
    s.onclose = null;
    s.onerror = null;
    try {
      s.close();
    } catch {
      // Already closed.
    }
  }

  private clearTimers(): void {
    if (this.staleTimer !== null) clearTimeout(this.staleTimer);
    if (this.reconnectTimer !== null) clearTimeout(this.reconnectTimer);
    this.staleTimer = null;
    this.reconnectTimer = null;
  }
}

/**
 * The set clock and track position between messages: advanced from the last message at real
 * time while the engine is live, re-anchored on each message, and never shown going backwards
 * within a session (the clock) or for the same track in a session (the position). It stops
 * while the engine is stalled or the connection is down.
 */
export class Clock {
  private session: string | null = null;
  private track: string | null = null;
  private shownNow = 0;
  private shownPosition = 0;

  /** Never run further than this past the last message: a lost message is not free time. */
  constructor(private readonly maxAheadS = 1.5) {}

  read(state: StatusState, nowMs: number): { now_s: number | null; position_s: number | null } {
    const s = state.status;
    if (!s || state.receivedAt === null) return { now_s: null, position_s: null };
    const running = state.connection === "live" && s.playing !== null;
    const elapsed = (nowMs - state.receivedAt) / 1000;
    const ahead = running ? Math.min(this.maxAheadS, Math.max(0, elapsed)) : 0;

    const now = s.now_s + ahead;
    this.shownNow = s.session_id === this.session ? Math.max(this.shownNow, now) : now;

    const track = s.playing?.track.id ?? null;
    const raw = s.playing?.position_s ?? null;
    let position: number | null = null;
    if (raw !== null) {
      const sameTrack = s.session_id === this.session && track === this.track;
      this.shownPosition = sameTrack ? Math.max(this.shownPosition, raw + ahead) : raw + ahead;
      position = this.shownPosition;
      const duration = s.playing?.duration_s ?? null;
      if (duration !== null) position = Math.min(position, duration);
    }
    this.session = s.session_id;
    this.track = track;
    return { now_s: this.shownNow, position_s: position };
  }
}
