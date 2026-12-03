// The engine's API token (RL-05, ADR 0019). The engine makes one at start; whoever opens the
// console puts it in the address (`/?token=…`, as `scripts/console` and the app do). At start
// the page moves it out of the address bar into memory, and into this tab's session storage
// so a reload keeps working. Every request carries it: `Authorization: Bearer` where the page
// sets headers, the `token` query parameter where it cannot (the WebSocket, images, the
// display window it opens). An engine started with `--no-token` needs none.

const STORAGE_KEY = "dj.api.token";
let token: string | null = null;

/**
 * Takes the token from the address, if there is one, and removes it from the address bar;
 * else keeps the one this tab already had. Call once, before the first request.
 */
export function takeToken(loc: Location = window.location, history: History = window.history) {
  const params = new URLSearchParams(loc.search);
  const given = params.get("token");
  if (given) {
    token = given;
    try {
      sessionStorage.setItem(STORAGE_KEY, given);
    } catch {
      // Memory only: a reload then needs the link again.
    }
    params.delete("token");
    const rest = params.toString();
    history.replaceState(history.state, "", `${loc.pathname}${rest ? `?${rest}` : ""}${loc.hash}`);
    return;
  }
  try {
    token = sessionStorage.getItem(STORAGE_KEY);
  } catch {
    token = null;
  }
}

/** The token this page holds, or null. */
export function apiToken(): string | null {
  return token;
}

/** Sets the token directly (tests). */
export function setApiToken(t: string | null) {
  token = t;
}

/** `url` with the token as its `token` query parameter, for what cannot carry a header. */
export function withToken(url: string): string {
  if (!token) return url;
  const [path, hash] = url.split("#", 2);
  const sep = (path ?? "").includes("?") ? "&" : "?";
  return `${path}${sep}token=${encodeURIComponent(token)}${hash !== undefined ? `#${hash}` : ""}`;
}

/** `init` with the token's `Authorization` header added. */
export function withAuth(init: RequestInit = {}): RequestInit {
  if (!token) return init;
  const headers = new Headers(init.headers);
  headers.set("Authorization", `Bearer ${token}`);
  return { ...init, headers };
}
