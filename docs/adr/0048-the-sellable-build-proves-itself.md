# ADR 0048: The sellable build proves itself

Status: Accepted (2026-12-03). M10 RL-11. Extends ADR 0024 (the two builds), ADR 0039 (no AAC
decoder in the sellable build), ADR 0040 (the app, updates, the licence file) and ADR 0041 (key
notation).

## Context

RL-01 to RL-08 and ST-06 each made one part of the sellable build true and proved it in its own
test. Nothing proved them together on the thing that would ship: the app bundle. RL-11 asks for
one command, `scripts/release --dry-run`, that fails loudly if any of eight conditions is false,
runs without the owner's credentials, and is run by CI for conditions 1 to 6 on every push; and
that flipping any one condition makes it fail.

## Decision

**The bundle is checked, not the tree.** `scripts/release-check APP` reads the bundle itself
(its Info.plist, files, engine binary and shell binary) and the source it was built from
(`models/MANIFEST*.toml`, `THIRD-PARTY-NOTICES`, `cargo tree` for the engine's recorded
features). It prints one PASS or FAIL line per check, under the condition's number:

| Condition | Checks |
|---|---|
| 1. Default features | `1.kind`: `DJBuildKind` is `sellable` (a personal bundle is refused); `1.features`: `DJEngineFeatures`, which `scripts/app` now writes, is empty or `licence-check`; `1.research-entries`: no research entry's name or hash in the bundled manifest, no research hash or URL in the engine; `1.research-files`: no file named as a research weight or research licence text, and no file over 1 MB with a research weight's hash, anywhere in the bundle; `1.no-aac`: `cargo tree` with the recorded features has no `symphonia-codec-aac` |
| 2. Notices and provenance | `2.notices`: the bundle's notices exist, equal the repository's and equal what the engine prints (`dj licenses`); `2.models`: the bundled manifest equals `models/MANIFEST.toml`, every `ship = "yes"` model is there at its hash with every provenance field counsel reads and its licence texts unchanged, and nothing else is in the models folder |
| 3. "camelot" | `3.word`: in no file of the bundle, in the engine's help for every command, in its API's status and library (one exception, below) |
| 4. The token | `4.token`: the bundled engine, started as the shell starts it (own port, own token, a state folder of its own, the silent device), answers 401 to status, a command and the licence without the token and 200 with it; the shell binary holds its arguments to the engine and not `--no-token` |
| 5. Off, no secrets | `5.licence`: Info.plist, the engine binary and its API agree the licence check is off; `5.updates`: no feed, no key, no automatic checks; `5.secrets`: no private-key header (PEM, OpenSSH, PGP), no key, certificate or keychain file name, no `LSEnvironment` |

**Every check is proven to catch its condition.** `scripts/release-check --self-test APP`
copies the bundle seventeen times, breaks one thing in each copy (DJBuildKind personal; a
research feature; a research manifest entry; a research weight file; a research hash in the
engine; the AAC feature; notices removed; notices changed; a model licence removed; a
provenance field removed; the word in the UI; an engine that runs without the token; a shell that
passes `--no-token`; the licence check on; a feed; a key; a private key file) and requires the
named check to fail on that copy, and an untouched copy to pass. This is the ticket's "flipping
any one condition makes it fail", run on the real bundle every time the dry run runs, rather
than on a fixture bundle that could drift from what `scripts/app` makes.

**Every release runs the bundle check.** `scripts/release` (signed or not) runs
`scripts/release-check` after `scripts/app` and stops before signing, the disk image or any
submission if it fails. `--licence-check` expects the check on, and a release with it is refused
while `dj_licence::PUBLIC_KEYS` are the placeholders (no licence could ever verify). `--personal`
is refused, as research features already were.

**The dry run** (`scripts/release --dry-run`, results in `target/release-dry-run/dry-run.txt`):
builds the app with no update settings, runs the bundle check and its self-test, makes and
verifies a disk image (then deletes it); runs `cargo deny check`, `npm run licenses` and
`npm run audit` (6); runs `scripts/perf` with the app's own engine and models (7: the app ships
no beat model, so this measures the DSP tracker); runs the M8 acceptance with the app's own
engine (`DJ_TEST_DJ`), so "the fixture gates pass" means this build reproduces the recorded
DSP record exactly (8); and measures the real-set aggregate with the app's engine and models
when a music folder is known (`DJ_EVAL_MUSIC` or `~/.config/dj/eval-music`), printing only the
aggregate. It never signs for distribution or submits anything, and ignores the signing
settings. Any FAIL makes it exit 1. `--ci` runs 1 to 6; CI's `release` job runs it on every
push.

**The one exception to "camelot nowhere".** Records and sessions written before RL-04 name the
key field `camelot`; ADR 0041 kept a read-only serde alias so they still load (the feedback
benchmark replays old records). A serde alias is a string the deserializer compares field names
with, so the lowercase word is in the engine binary once, as data it reads and never shows or
writes. Disguising the string to pass a grep would hide it, not remove it. So the check allows
exactly that: the lowercase word in the engine binary at most `KNOWN_ALIAS_COPIES` (1) times,
only while the source holds exactly `KNOWN_ALIASES` (2) `alias = "camelot"` lines, and never
with a capital letter, in any other file, in any help text or in an API answer. A new
occurrence anywhere fails the check. Counsel is asked whether a field name read from old local
files is a use of the mark at all (`docs/release/questions-for-counsel.md`); if it is, the
fallback is a one-time migration of old records on first run, after which the alias goes.

## Consequences

- The release path has one gate a person or CI can run without credentials, and a release that
  would ship research weights, a personal build, an AAC decoder, a missing notice, an open API,
  an updater or a licence check switched on by accident cannot be signed by the script.
- The checks read binaries with `grep` and `strings`-like searches: they find what is in a file,
  not what a program does at run time. The behaviours that matter at run time (the token, the
  licence check) are checked by running the engine.
- Step 7 inherits PF-01's budgets and their state: where `docs/acceptance/m10.md` lists a
  budget under "Not met", the dry run fails on it too, and says so. That is the gate working,
  not a fault of the dry run.
- `scripts/app` records `DJEngineFeatures` and `DJLicenceCheck` in Info.plist; the shell reads
  the second.
