# ADR 0020: Licensing policy for npm packages

Status: Accepted (2026-12-01). Extends ADR 0002.

## Context

ADR 0002 allows only permissive licences (and MPL-2.0) because the product may ship
closed-source and commercially, and enforces it with cargo-deny. cargo-deny sees Rust crates
only. The UI (ADR 0018) brings npm packages: a few end up in the JavaScript bundle served to
browsers; most are build and test tools that never ship.

## Decision

- **One list.** `ui/scripts/licenses.mjs` reads the allowed licences from the
  `[licenses] allow` list in `deny.toml`. Rust crates and npm packages are judged against the
  same list, and changing it is one edit.
- **Every package in the lockfile is checked**, including development-only ones, as ADR 0002
  does for dev-dependencies. A package without a declared licence fails.
- **SPDX expressions:** `OR` needs one allowed side, `AND` needs both. A `WITH` exception is
  never allowed automatically; it needs a decision here.
- **Packages that can ship** (the production dependency tree: `dependencies` and what they
  pull in) must be on the list exactly.
- **Development-only exceptions** are named per package, with the reason, in
  `DEV_EXCEPTIONS` in the script. Today:

  | Package | Licence | Why it is acceptable |
  |---|---|---|
  | tslib | 0BSD | Public-domain equivalent; optional dependency of the bundler's WebAssembly fallback; never shipped |
  | lru-cache | BlueOak-1.0.0 | Permissive, no copyleft; used by test tooling only; never shipped |

- **Advisories:** `npm audit --omit=dev --audit-level=high` (`npm run audit`) for what ships.
- CI runs `npm run licenses` in the `ui` job.

## Consequences

- Adding an npm package means running `npm run licenses` before committing; CI rejects
  violations.
- An exception is a reviewed change to this ADR and the script together.
- The JavaScript bundle carries MIT code (React) that needs attribution in a distributed
  product, so the third-party notices file on the backlog must cover the bundle too.
