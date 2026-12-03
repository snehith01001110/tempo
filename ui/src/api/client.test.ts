import { shellBridge } from "../host/shell.ts";
import { ApiError, createClient, newId } from "./client.ts";
import type { Ack } from "./types.gen.ts";

const ack = (over: Partial<Ack> = {}): Ack => ({
  request_id: "r",
  accepted: true,
  effective_at_s: 12.5,
  message: "skipping",
  ...over,
});

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

/** A fetch that answers from `answers` in order and records what it was sent. */
function scripted(answers: Array<Response | Error | "hang">) {
  const sent: Array<{ url: string; body: unknown }> = [];
  const fetch = vi.fn(async (url: RequestInfo | URL, init?: RequestInit) => {
    sent.push({ url: String(url), body: init?.body ? JSON.parse(String(init.body)) : null });
    const next = answers.shift();
    if (next === undefined) throw new Error("no more answers");
    if (next === "hang") {
      return new Promise<Response>((_, reject) => {
        init?.signal?.addEventListener("abort", () =>
          reject(new DOMException("aborted", "AbortError")),
        );
      });
    }
    if (next instanceof Error) throw next;
    return next;
  });
  return { fetch: fetch as unknown as typeof globalThis.fetch, sent };
}

const noSleep = async () => {};

test("an accepted command returns its acknowledgement", async () => {
  const { fetch, sent } = scripted([json(ack())]);
  const client = createClient({ fetch, sleep: noSleep });
  await expect(client.sendCommand({ kind: "skip" })).resolves.toEqual(ack());
  expect(sent).toHaveLength(1);
  const body = sent[0]?.body as Record<string, unknown>;
  expect(body.kind).toBe("skip");
  expect(body.caller).toBe("operator-ui");
  expect(typeof body.request_id).toBe("string");
  expect(typeof body.idempotency_key).toBe("string");
  expect(body.request_id).not.toBe(body.idempotency_key);
});

test("a refused command is a result, not an error", async () => {
  const refused = ack({ accepted: false, effective_at_s: null, message: "unknown track" });
  const { fetch } = scripted([json(refused)]);
  const client = createClient({ fetch, sleep: noSleep });
  await expect(client.sendCommand({ kind: "play_next", track: "nope" })).resolves.toEqual(refused);
});

test("a 503 is retried with the same idempotency key", async () => {
  const { fetch, sent } = scripted([
    new Response("control loop busy", { status: 503 }),
    json(ack()),
  ]);
  const client = createClient({ fetch, sleep: noSleep });
  await expect(client.sendCommand({ kind: "skip" })).resolves.toEqual(ack());
  expect(sent).toHaveLength(2);
  const [a, b] = sent.map((s) => s.body as Record<string, unknown>);
  expect(a?.idempotency_key).toBe(b?.idempotency_key);
  expect(a?.request_id).toBe(b?.request_id);
});

test("a network error is retried, then reported", async () => {
  const { fetch, sent } = scripted([
    new TypeError("Failed to fetch"),
    new TypeError("Failed to fetch"),
  ]);
  const client = createClient({ fetch, sleep: noSleep, retries: 1 });
  const err = await client.sendCommand({ kind: "skip" }).catch((e: unknown) => e);
  expect(err).toBeInstanceOf(ApiError);
  expect((err as ApiError).kind).toBe("unavailable");
  expect(sent).toHaveLength(2);
});

test("an attempt that hangs times out and is retried", async () => {
  const { fetch, sent } = scripted(["hang", json(ack())]);
  const client = createClient({ fetch, sleep: noSleep, timeoutMs: 20 });
  await expect(client.sendCommand({ kind: "skip" })).resolves.toEqual(ack());
  expect(sent).toHaveLength(2);
});

test("timeouts on every attempt are reported as a timeout", async () => {
  const { fetch } = scripted(["hang", "hang"]);
  const client = createClient({ fetch, sleep: noSleep, timeoutMs: 10, retries: 1 });
  const err = (await client.sendCommand({ kind: "skip" }).catch((e: unknown) => e)) as ApiError;
  expect(err.kind).toBe("timeout");
});

test("the default timeout outlasts the engine's 2 s reply limit", async () => {
  const { fetch } = scripted(["hang"]);
  vi.useFakeTimers();
  try {
    const client = createClient({ fetch, sleep: noSleep, retries: 0 });
    const pending = client.sendCommand({ kind: "skip" }).catch((e: unknown) => e);
    await vi.advanceTimersByTimeAsync(2500);
    expect(vi.getTimerCount()).toBeGreaterThan(0); // still waiting at 2.5 s
    await vi.advanceTimersByTimeAsync(2000);
    expect(((await pending) as ApiError).kind).toBe("timeout");
  } finally {
    vi.useRealTimers();
  }
});

test("a malformed body is an error and is not retried", async () => {
  const { fetch, sent } = scripted([new Response("<html>", { status: 200 })]);
  const client = createClient({ fetch, sleep: noSleep });
  const err = (await client.sendCommand({ kind: "skip" }).catch((e: unknown) => e)) as ApiError;
  expect(err.kind).toBe("malformed");
  expect(sent).toHaveLength(1);

  const { fetch: f2 } = scripted([json({ ok: true })]);
  const err2 = (await createClient({ fetch: f2, sleep: noSleep })
    .sendCommand({ kind: "skip" })
    .catch((e: unknown) => e)) as ApiError;
  expect(err2.kind).toBe("malformed");
});

test("a 4xx carries the engine's text and is not retried", async () => {
  const { fetch, sent } = scripted([new Response("missing field `caller`", { status: 422 })]);
  const client = createClient({ fetch, sleep: noSleep });
  const err = (await client.sendCommand({ kind: "skip" }).catch((e: unknown) => e)) as ApiError;
  expect(err.kind).toBe("http");
  expect(err.status).toBe(422);
  expect(err.detail).toContain("caller");
  expect(sent).toHaveLength(1);
});

test("a command is not retried once the engine has restarted", async () => {
  let session = "s-1";
  const { fetch, sent } = scripted([new Response("", { status: 503 }), json(ack())]);
  const client = createClient({
    fetch,
    sessionId: () => session,
    sleep: async () => {
      session = "s-2";
    },
  });
  const err = (await client.sendCommand({ kind: "skip" }).catch((e: unknown) => e)) as ApiError;
  expect(err.kind).toBe("session_changed");
  expect(sent).toHaveLength(1);
});

test("the library is fetched and checked", async () => {
  const lib = { session_id: "s", folder: null, tracks: [] };
  const { fetch, sent } = scripted([json(lib)]);
  await expect(createClient({ fetch }).getLibrary()).resolves.toEqual(lib);
  expect(sent[0]?.url).toBe("/v1/library");
});

test("ids work without randomUUID (plain HTTP on a LAN)", () => {
  const original = globalThis.crypto.randomUUID;
  try {
    Object.defineProperty(globalThis.crypto, "randomUUID", {
      value: undefined,
      configurable: true,
    });
    const a = newId();
    const b = newId();
    expect(a).toMatch(/^[0-9a-f]{32}$/);
    expect(a).not.toBe(b);
  } finally {
    Object.defineProperty(globalThis.crypto, "randomUUID", { value: original, configurable: true });
  }
});

test("the picker call waits for the person and is never retried", async () => {
  const { fetch, sent } = scripted([new Response("busy", { status: 503 })]);
  const client = createClient({ fetch, sleep: noSleep, timeoutMs: 10 });
  const err = (await client.pickFolder().catch((e: unknown) => e)) as ApiError;
  expect(err.kind).toBe("unavailable");
  expect(sent).toHaveLength(1);
  expect(sent[0]?.url).toBe("/v1/library/pick");

  // Slower than the normal timeout: still answered.
  const ack = { accepted: false, cancelled: true, folder: null, message: "no folder chosen" };
  const slow = vi.fn(
    (_url: RequestInfo | URL, _init?: RequestInit) =>
      new Promise<Response>((ok) => setTimeout(() => ok(json(ack)), 50)),
  ) as unknown as typeof globalThis.fetch;
  await expect(createClient({ fetch: slow, timeoutMs: 10 }).pickFolder()).resolves.toEqual(ack);
});

test("a folder is chosen by path", async () => {
  const ack = { accepted: true, cancelled: false, folder: "/m", message: "analysing" };
  const { fetch, sent } = scripted([json(ack)]);
  await expect(createClient({ fetch }).chooseFolder("/m")).resolves.toEqual(ack);
  expect(sent[0]).toEqual({ url: "/v1/library/folder", body: { folder: "/m" } });
});

test("inside the app the folder comes from its open panel, then goes by path", async () => {
  const asked: unknown[] = [];
  const shell = {
    postMessage: async (m: unknown) => {
      asked.push(m);
      return asked.length === 1 ? null : "/Music/set";
    },
  };
  const ack = { accepted: true, cancelled: false, folder: "/Music/set", message: "analysing" };
  const { fetch, sent } = scripted([json(ack)]);
  const client = createClient({ fetch, shell });
  // Closed without choosing: nothing is sent to the engine.
  await expect(client.pickFolder()).resolves.toMatchObject({ cancelled: true, accepted: false });
  expect(sent).toHaveLength(0);
  await expect(client.pickFolder()).resolves.toEqual(ack);
  expect(asked).toEqual([{ op: "pickFolder" }, { op: "pickFolder" }]);
  expect(sent).toEqual([{ url: "/v1/library/folder", body: { folder: "/Music/set" } }]);
});

test("the app's bridge is found only where the app put it", () => {
  expect(shellBridge({})).toBeNull();
  expect(shellBridge({ webkit: { messageHandlers: {} } })).toBeNull();
  const handler = { postMessage: async () => null };
  expect(shellBridge({ webkit: { messageHandlers: { djShell: handler } } })).toBe(handler);
});
