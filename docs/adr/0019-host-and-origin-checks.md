# ADR 0019: Host and Origin checks in front of the API

Status: Accepted (2026-12-01). Amends a consequence of ADR 0016.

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
- This is not authentication. Anything that can send raw HTTP to the port, without a
  browser's rules, is still trusted. Listening beyond loopback, the booth tablet and guests
  still wait for the backlog item "API authentication and rate limits".
- Reaching the API by another name (a `.local` name, a LAN address) needs `--allow-host`.
