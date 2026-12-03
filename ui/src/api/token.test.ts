import { createClient } from "./client.ts";
import { eventsUrl } from "./status.ts";
import { apiToken, setApiToken, takeToken, withAuth, withToken } from "./token.ts";

afterEach(() => {
  setApiToken(null);
  sessionStorage.clear();
  window.history.replaceState(null, "", "/");
});

test("the token leaves the address bar for memory; a reload in the tab keeps it", () => {
  window.history.replaceState(null, "", "/?token=abc123&story=blend#/library");
  takeToken();
  expect(apiToken()).toBe("abc123");
  // The rest of the address stays as it was.
  expect(window.location.search).toBe("?story=blend");
  expect(window.location.hash).toBe("#/library");
  expect(window.location.href).not.toContain("abc123");
  // A reload of this tab: no token in the address, the tab still has it.
  setApiToken(null);
  takeToken();
  expect(apiToken()).toBe("abc123");
});

test("no token: requests go out as before (an engine with --no-token)", () => {
  takeToken();
  expect(apiToken()).toBeNull();
  expect(withToken("/v1/tracks/ab/art")).toBe("/v1/tracks/ab/art");
  expect(withAuth({ method: "GET" })).toEqual({ method: "GET" });
});

test("the token rides on what cannot carry a header, and on every request", async () => {
  setApiToken("t-1");
  expect(withToken("/v1/tracks/ab/art")).toBe("/v1/tracks/ab/art?token=t-1");
  expect(withToken("/?x=1#/display")).toBe("/?x=1&token=t-1#/display");
  expect(eventsUrl({ protocol: "http:", host: "127.0.0.1:7878" })).toBe(
    "ws://127.0.0.1:7878/v1/events?token=t-1",
  );
  const seen: Headers[] = [];
  const spy = vi.spyOn(globalThis, "fetch").mockImplementation(async (_url, init) => {
    seen.push(new Headers(init?.headers));
    return new Response(JSON.stringify({ session_id: "s", folder: null, tracks: [] }), {
      status: 200,
    });
  });
  const client = createClient();
  await client.getLibrary().catch(() => null);
  expect(seen[0]?.get("Authorization")).toBe("Bearer t-1");
  spy.mockRestore();
});

test("a refused key is told apart from an engine that is not there", async () => {
  const answer = (status: number) =>
    createClient({ fetch: async () => new Response("", { status }) });
  expect(await answer(401).checkKey?.()).toBe("refused");
  expect(await answer(200).checkKey?.()).toBe("ok");
  const gone = createClient({
    fetch: async () => {
      throw new TypeError("connection refused");
    },
  });
  expect(await gone.checkKey?.()).toBe("unreachable");
});
