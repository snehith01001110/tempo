# ADR 0019: Host and Origin checks in front of the API

Status: Accepted (2026-12-01). Amends a consequence of ADR 0016. Amended 2026-12-03 (M10, RL-05):
a token in front of the API, and a rate limit on commands.

## Context

ADR 0016 left the API without authentication: it binds to localhost and trusts its callers.
That held while the callers were curl and scripts. M7 puts a browser on the same machine
(ADR 0018), and a browser runs pages from anywhere:

- **Cross-site requests.** A JSON `POST` from another origin needs a CORS preflight the API
  never grants, so it is already blocked. A WebSocket is not covered by CORS: any page could
  open `/v1/events` and read the set as it plays.
- **DNS rebinding.** A hostile name first resolves to its own server, then to 127.0.0.1. Its
  page is then same-origin with the API, and CORS no longer applies to anything.

## Decision

Every request passes two checks before it reaches a route. A refusal is `403` with a reason.

- **Host.** The `Host` header must be the bound address (the one the listener got, so port 0
  works in tests), `localhost:<port>`, `127.0.0.1:<port>` or `[::1]:<port>`, compared
  without case. `--allow-host` adds names; a name without a port means the API's port.
  A rebinding page sends its own name and is refused.
- **Origin.** When the request carries `Origin`, it must be the API's own origin under one of
  the allowed hosts, or one added with `--allow-origin`. A request without `Origin` is not
  from a page (curl, the tests, scripts) and passes. Same-origin page requests carry the
  server's own origin when they carry one at all.

The UI dev server proxies `/v1` to the engine with `changeOrigin`, so the engine sees its own
`Host`, and `scripts/console --dev` passes the dev server's origin with `--allow-origin`.

## Consequences

- Every documented curl command keeps working.
- This is not authentication: anything that can send raw HTTP to the port, without a
  browser's rules, would still be trusted. The amendment below closes that.
- Reaching the API by another name (a `.local` name, a LAN address) needs `--allow-host`.

## Amendment (2026-12-03, M10, RL-05): a token, and a rate limit

Before the app is on other people's Macs, the API answers only its own console.

- **A token per start.** `dj serve` makes 32 random bytes (`/dev/urandom`, 64 hex digits) and
  prints them once; a script that starts the engine may choose the token with `DJ_API_TOKEN`
  (`scripts/console`, the end-to-end tests, the recorders, `dj bench`), so nothing has to
  parse it. `--no-token` keeps the behaviour before M10, for development and tests only; the
  app bundle (RL-06) will never pass it.
- **What needs it.** Everything under `/v1/` that changes something or names a song: every
  `POST`, the event stream, the status (it names the playing song), the library, tracks,
  waveforms, artwork, transitions, ratings. Open without it: `/v1/licenses`, `/v1/metrics`
  (numbers only) and the console's own files, which are the same for everyone and must load
  before the page has a token. A refusal is `401` with `WWW-Authenticate: Bearer` and a
  sentence saying where the token comes from. The token is compared in constant time.
- **How it travels.** `Authorization: Bearer <token>`; or `?token=<token>` where a browser
  cannot set a header: the WebSocket and `<img>` artwork. The console is opened at
  `/?token=…`; the page takes it out of the address bar at once (`history.replaceState`)
  and keeps it in memory and in the tab's session storage, so a reload works and nothing
  persists past the tab. It hands it to the display window it opens the same way.
- **Order.** Host and Origin checks run first (`403`), then the token (`401`), then the rate
  limit (`429`).
- **Rate limit.** `POST` requests are counted per client address in a token bucket: 100 at
  once, 50 a second sustained. A held key repeats at about 30 a second and is never refused;
  a runaway loop is. All local clients share 127.0.0.1, so in practice it is one budget for
  the Mac, still far above what a person sends.

Consequences: the documented curl commands carry `-H "Authorization: Bearer $token"`. A
restarted engine has a new token, so an open console shows that the engine refused its key and
says to open the console again from the engine's link. Same-user programs that can read the
engine's environment or the browser's memory are out of scope: the boundary is "another
program that only reaches the port". Guests and a booth tablet beyond loopback still need more
(per-device tokens, TLS); that stays in the backlog.
