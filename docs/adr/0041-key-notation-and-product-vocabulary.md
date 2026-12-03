# ADR 0041: Key notation, and one place for the product's name

Status: Accepted (2026-12-03). Amends ADR 0016 (the API's library type) and ADR 0022 (the
wording of S9).

## Context

Keys reached people as number-and-letter codes (`8A` for A minor): the API's library field
was named after the notation, the console showed those codes, and `dj_core::music` named its
type after it. That notation's name is reported to be another company's registered mark
(`docs/m10/plan.md` section 2.4; not confirmed at a registry, counsel checks, section 8).
Other DJ software shows keys as Open Key codes (`1m` for A minor, `1d` for C major) and as
musical names. Separately, the product has no cleared name yet, and the name `dj` was
written into the window title, the first screen, the display, the folder picker's prompt and
the API document by hand.

## Decision

**What a key code is.** `dj_core::music::CirclePosition` is a key's place on the circle of
fifths (`fifths`, 0 to 11 above C major or A minor) and its mode. `Key::circle_position`
gives it; `Key::relation` and `CirclePosition::relation` say whether two keys are the same,
adjacent, relative or clash. It prints as Open Key (`1m`) and parses from Open Key and from the
number-and-letter codes, because file tags and older records carry those.

**The API.** `LibraryTrack.camelot` becomes `key_code`, an Open Key code, with
`key_notation: "open_key"` beside it, so the notation is named and a later notation can be
added without guessing. `LibraryView.letter_key_codes` tells the console whether the build
allows number-and-letter codes: true only in the personal build (`research-models`), false
in the sellable build until counsel answers. Golden files (`schemas/`, the UI's types and
fixtures) changed with it, deliberately.

**Compatibility.** Transition records (`transitions.jsonl`, `RecordTrack`) now write
`key_code` in Open Key and read the old field name through a serde alias; the old records hold
number-and-letter codes, which the parser reads, so key relations in the feedback report and
the replay benchmark compare old and new records. The library type takes the same alias. The
alias is the one place the old word remains in the binary; it is never shown or sent. Sessions
never stored the field.

**The console.** A setting "Show keys as", in the Library sheet and kept in the browser
(`dj.keys.notation`): names and Open Key (the default: `A minor · 1m`, `Am · 1m` where space is
short), names, Open Key, and number-and-letter codes only when the engine says its build
allows them. A choice of number-and-letter codes made against a personal build falls back to
the default against a sellable one. The control screen, the library and the artwork tiles
read the setting; the old display scenes (now in the mock-ups only) stay pure functions of
data and use the default. The tiles keep their hues (C major and A minor at 210°).

**Words.** S9 reads "clash on the circle of fifths" in the audit report and its docs; the
failure name `key clash` is unchanged, because records and the benchmark match on it. We say
"stems" and never use another product's feature name ("Automix", "Neural Mix") for ours.
`crates/dj-cli/tests/vocabulary.rs` fails if the notation's name or those feature names appear
in the schemas, the API document, the console's source or its built bundle, the third-party
notices, the default configuration or any `dj` help text. Old ADRs, plans and acceptance
records keep their history; ADR 0022's S9 line now describes current behaviour.

**The product's name** is `dj_core::PRODUCT_NAME` on the Rust side (the folder picker's
prompt, the API schema's title) and `PRODUCT_NAME` in `ui/src/product.ts` on the UI side (the
window title, written into `index.html` at build time by a Vite plugin; the first screen; the
display). Both say `dj` today; change both when a name is cleared. The `dj` command and the
state directory (`~/Library/Application Support/dj`, `STATE_DIR_NAME` in
`crates/dj-cli/src/paths.rs`) keep their names: renaming the directory would strand every
library, set log and rating made so far, so it waits for a migration when the name is chosen
(a follow-up, in `docs/backlog.md`).

## Consequences

- Code that called `Key::camelot()` calls `Key::relation` or `Key::circle_position`; the
  analysis, planner and audit decide exactly as before (the mapping is tested for all 24 keys
  in both notations).
- A client reading `camelot` from the library must read `key_code`; its values are Open Key
  codes now.
- Turning number-and-letter codes on in the sellable build, if counsel allows it, is one line
  in `crates/dj-cli/src/play.rs` (`letter_key_codes`).
