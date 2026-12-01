// A WebSocket stand-in for unit tests: the test opens it, sends messages and drops it.
import type { SocketLike } from "../api/status.ts";

export class FakeSocket implements SocketLike {
  static all: FakeSocket[] = [];
  onopen: ((ev: Event) => void) | null = null;
  onmessage: ((ev: MessageEvent) => void) | null = null;
  onclose: ((ev: CloseEvent) => void) | null = null;
  onerror: ((ev: Event) => void) | null = null;
  closed = false;

  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }

  static reset(): void {
    FakeSocket.all = [];
  }

  static get last(): FakeSocket {
    const s = FakeSocket.all.at(-1);
    if (!s) throw new Error("no socket was opened");
    return s;
  }

  open(): void {
    this.onopen?.(new Event("open"));
  }

  send(message: unknown): void {
    const data = typeof message === "string" ? message : JSON.stringify(message);
    this.onmessage?.(new MessageEvent("message", { data }));
  }

  /** The server goes away. */
  drop(): void {
    this.closed = true;
    this.onclose?.(new CloseEvent("close"));
  }

  close(): void {
    this.closed = true;
  }
}
