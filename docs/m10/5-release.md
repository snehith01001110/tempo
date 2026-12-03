# M10 tickets 5: a build that could be sold, and the hand-over

Read `plan.md` first. The owner wants to be able to charge for this one day, by direct
download from their own website with a licence key, with everything prepared and switched off
until wanted. These tickets build everything that needs no account, no payment and no lawyer,
and leave a short, exact list of what does (`plan.md` section 8). File references are to
commit e866fb9.

Nothing in this file is legal advice, and no ticket here asks the executor to make a legal
judgement. Where the law is the question, the ticket prepares the facts and the draft, and the
question goes to counsel.

## What stands between today and a sale

| | Today | Ticket |
|---|---|---|
| An AAC decoder is in the binary; AAC decoders are licensed per product | symphonia with its `aac` feature (`Cargo.toml:36`) | RL-01 |
| Models come from other people's servers; one has a training-data note nobody has reviewed | `models/MANIFEST.toml`, `scripts/fetch-models` | RL-02 |
| No third-party notices | none | RL-03 |
| "Camelot" in the API and on screen; no single place for the product's name | `camelot` in `schemas/api.schema.json`, `docs/api.md`, `dj_core::music`, twelve UI files | RL-04 |
| Any page in a browser on the Mac can call the API | 127.0.0.1:7878, host and origin checks only (ADR 0019) | RL-05 |
| No app: a command line and a script | `scripts/console` | RL-06 |
| No signing, notarization, installer or updates | none | RL-07 |
| No licence check | none | RL-08 |
| No EULA, privacy statement or terms; no licence on the repository | none | RL-09 |
| Research-only weights could reach a build | the wall is ST-01 | RL-11 proves it |

Decisions made here so nobody has to ask: the sellable build targets macOS 26 and later (CI's
platform), with the features that need macOS 27 (ST-06) checked at run time; it ships as one
app for Apple Silicon, with no Intel build; the licence check and the updater exist and are
off by default.

## Tickets

#### RL-01 · AAC through the system; DRM files refused · L

**Why.** Store-bought tracks are often `.m4a`. symphonia decodes AAC-LC only, without gapless
trimming, and no HE-AAC (ADR 0009; a backlog item since M1). Separately, bundling an AAC
decoder makes the product a licensed "decoder product" in the eyes of the patent pool; using
the decoder that ships with macOS is the route with the least exposure (counsel confirms,
`plan.md` section 8).

**Do.**
- A second implementation of the `Decoder` trait (`crates/dj-core/src/decode.rs`) on
  AudioToolbox, for AAC-LC, HE-AAC and ALAC in `.m4a` and `.mp4`, with gapless trimming from
  the file's own metadata. FFI in an `ffi` module with `// SAFETY:` comments.
- Its `id()` includes the macOS build, and a track's analysis stays tied to the decoder that
  made it (ADR 0009), so an OS update does not shift beats under an old analysis: a changed
  id re-analyses. Prove the same file decodes to identical samples twice.
- **Which decoder handles which file** is one table. AAC goes to AudioToolbox in every build.
  In the sellable build symphonia is compiled without its `aac` feature (a cargo feature on
  our side selects it), so no AAC decoder is in the binary; a test inspects the dependency
  features of the sellable configuration.
- **Protected files** (FairPlay `.m4p`, protected `.m4a`): detect them and skip them with a
  plain message in the library ("protected by DRM; cannot be played"). Never attempt to
  decode them.
- Window decoding (PF-04) works through this decoder too, sample-identical to a whole decode.
- Fixtures: AAC-LC, HE-AAC and ALAC files made from the synthetic fixtures by the system's
  own encoder (`afconvert`), committed small like the MP3 fixtures, with a script beside
  `scripts/make-mp3-fixtures`.
- Align ADR 0009 with what is true (ADR 0039).

**Done when.** The M1 acceptance checks pass on the new fixtures (beats land where truth says,
within the existing tolerances, which proves the trimming); HE-AAC plays; a protected file is
refused cleanly (a test with a file whose header marks it protected); the sellable
configuration has no AAC decoder; `cargo deny check` passes.

#### RL-02 · Where each model comes from, and a mirror the owner controls · M

**Do.**
- **A provenance record per model** in the manifest, complete enough for counsel: code
  licence, weights licence, what is known about the training data and its terms, the source
  URL, the hash, and whether it may ship. Beat This! already carries its training-data note;
  the splitters and Whisper get theirs.
- **Fetch from a base URL.** `scripts/fetch-models` takes `DJ_MODELS_BASE_URL`; by default it
  uses today's sources. `docs/release/models-mirror.md` says exactly which files to upload
  where, with their hashes and the licence texts that must sit beside them. Uploading is the
  owner's (`plan.md` section 8). The app bundle carries shippable models inside it (RL-06),
  so a buyer's Mac fetches nothing.
- **A fallback if the beat model cannot ship.** Measure what the sellable build would lose
  without it: the M1 acceptance and the real-set aggregate with the DSP tracker only, and the
  share of tracks that stay fit for beat-matching. Record it. Then spend the ticket's
  remaining time on the DSP tracker's known weak spot (backlog: swung and breakbeat material,
  `dnb_170` and `swing_96`), fixing the analyzer, never the fixtures.

**Done when.** The manifest test requires the new fields for every entry; the mirror note
exists; the DSP-only numbers are in `docs/acceptance/m10.md`.

#### RL-03 · Third-party notices and a licences screen · M

**Do.**
- Generate `THIRD-PARTY-NOTICES` for a release build: every Rust crate in the sellable
  configuration with its licence text and copyright lines; every package in the UI bundle
  (the existing licence script knows them); and a hand-kept list for code that tools cannot
  see: Signalsmith Stretch and Signalsmith Linear (vendored C++ inside the
  `signalsmith-stretch` crate), SQLite, BLAKE3, any signal code ported in ST-02, each
  shippable model's licence, and Sparkle's own notices if RL-07 bundles it.
- **MPL-2.0** (the symphonia crates): a statement that they are used unmodified and where
  their source is. If any is ever patched, the notice must point to the patched source.
- A generator tool may be a development dependency only if its licence is on the allow list;
  otherwise write the generator from `cargo metadata`.
- CI regenerates the file and fails if it differs. The console gets a Licences sheet that
  shows it (SH-08's style), and `dj licenses` prints it.

**Done when.** The file is generated and checked in CI; a test fails if a dependency of the
sellable configuration is missing from it; the sheet shows it.

#### RL-04 · Neutral vocabulary: key notation, and one place for the product name · M

**Why.** "Camelot" is reported as another company's registered mark (not confirmed at the
registry; counsel checks). Other DJ software shows keys as Open Key codes and musical names.
And the product has no cleared name yet, so its name should be one thing to change.

**Do.**
- **Keys.** A setting for how keys are shown: musical names ("A minor") and Open Key codes
  (1m to 12m, 1d to 12d) by default. The 8A-style codes are kept as a third option that is
  off in the sellable build until counsel answers. The API field `camelot` becomes
  `key_code` with the notation named beside it; `dj_core::music::Camelot` and its method are
  renamed to describe what they are (a position on the circle of fifths and a mode). The word
  leaves the schema, the API document, the UI, and ADR text that describes current behaviour
  (old ADRs keep their history with a note). The scorecard's S9 is reworded to "clash on the
  circle of fifths".
- **Compatibility:** records and sessions written before this still load (an alias on read).
  Golden files change deliberately.
- **The product's name** appears in one constant on the Rust side and one on the UI side
  (the window title is `dj` in `ui/index.html`; the folder picker's prompt names it in
  `crates/dj-server/src/folder.rs`; the state directory is named in
  `crates/dj-cli/src/paths.rs`). Everything shown to a user reads the constant. The state
  directory's name does not change in this plan (it would need a migration); record that as
  a follow-up for when the name is chosen.
- Other marks: say "stems" (ordinary audio vocabulary) and never use another product's logo
  or feature name ("Automix", "Neural Mix") for ours.

**Done when.** A test greps the shipped surfaces (schema, API document, UI bundle, CLI help)
for "camelot" and finds nothing; old records load; the notation setting is covered by UI
tests; ADR 0041.

#### RL-05 · A token on the local API · M

**Why.** The API trusts whoever reaches 127.0.0.1:7878. Host and origin checks (ADR 0019)
stop other websites' scripts in a browser, but not another program on the Mac. Before the
app is on other people's machines the API should answer only its own console (backlog:
"API authentication").

**Do.**
- At start the engine makes a random token. Requests that change anything, and the event
  stream, must carry it. The console receives it with the page (the bundled app passes it to
  its own window; `scripts/console` puts it in the URL it opens and the UI moves it out of
  the address bar into memory).
- `--no-token` keeps today's behaviour for development and tests, never the default in the
  app bundle. The port becomes any free port in the bundle (RL-06), fixed in development.
- A rate limit per client on commands, generous enough for a held key.
- Metrics and status stay readable without the token only if they name no song; otherwise
  they need it too.

**Done when.** API tests: without the token a command is refused with a clear error; with it,
it works; the end-to-end tests run with the token; `docs/api.md` and ADR 0019 are updated.

#### RL-06 · The app: a bundle with the engine inside · L

**Why.** Buyers will not run a script. And a folder chosen in a native open panel is allowed
by macOS without a privacy prompt, where a path typed into a web page is not.

**Do.**
- **First, the smallest program that could fail:** a Swift app, built from the command line
  (the dev Mac has Swift 6.4; no Xcode project), that opens a window with a `WKWebView`
  showing a local page that draws with WebGL2. If WebGL2 or the frame rate is not adequate in
  `WKWebView`, the shell instead starts the engine and opens the default browser; record the
  finding in ADR 0040 and continue with that shape.
- **The shell:** starts the bundled `dj` engine as a child on a free port with a token
  (RL-05), shows the console in its window, offers the native folder picker (replacing the
  `osascript` dialog in `crates/dj-server/src/folder.rs` when the shell is present), quits
  the engine cleanly when the window closes, and shows a plain message if the engine dies.
  A menu holds Open Display, Licences, Check for Updates (disabled until RL-07 is configured)
  and About (version, build, the personal-build label where it applies).
- **The bundle:** `Contents/MacOS` (the shell and the engine), `Contents/Resources` (the
  built UI, the shippable models with their licences, the notices), an `Info.plist` with the
  minimum macOS, the audio and folder usage descriptions, and the name from RL-04.
- **State** stays where `paths.rs` puts it. The first run of the app does not touch a
  library made by the command line except to read it.
- The UI must work in WebKit: add the WebKit engine to the Playwright runs for the console
  flow and the show's frozen frames, and fix what differs.
- `scripts/app` builds the bundle from a clean tree, ad-hoc signed with the hardened runtime
  so it runs on the dev Mac. It builds the sellable configuration only.

**Done when.** `scripts/app` produces an app that, on the dev Mac with `DJ_HOME` under
`target/`, starts, lets a folder be chosen in the native panel, plays the fixture set through
a transition (the silent device), and quits without leaving a process. The WebKit end-to-end
run passes. ADR 0040.

#### RL-07 · Signing, notarization, disk image, updates: scripted, waiting for the account · M

**Do.**
- `scripts/release`: builds the app (RL-06), then, if `DJ_SIGN_IDENTITY` and
  `DJ_NOTARY_PROFILE` name a Developer ID identity and a stored notary profile, signs every
  executable with the hardened runtime and a timestamp, makes a disk image, submits it,
  staples the result and verifies it with the system's own assessment tool. Without them it
  stops after the ad-hoc build and says what is missing. The executor never has these and
  never submits anything.
- An entitlements file with only what is needed (audio output needs none; no debugging
  entitlement).
- **Updates:** Sparkle 2 in the shell (check its licence and its bundled parts' licences
  first and add them to the notices), with the feed URL and the public key read from the
  bundle's settings and **empty by default**, which disables checking. A test feed served
  from `target/` and a throwaway key made for the test prove an update from one test build
  to the next. Real keys are the owner's to make (`plan.md` section 8).
- `docs/release/first-launch.md`: the test matrix the owner runs once signing exists
  (downloaded and quarantined; from a disk image; music on the internal disk, in Documents,
  on an external drive, on a network share), with what should happen in each.

**Done when.** `scripts/release` without credentials produces the ad-hoc app and a disk image
and prints the remaining steps; the update test passes with the throwaway key; no secret or
key is in the repository (a test scans for private-key headers).

#### RL-08 · The licence file, built and switched off · M

**Do.**
- **The format:** a small signed text file: who it is for, the product, the major version it
  covers, the issue date, an optional expiry, signed with Ed25519. The app verifies it against
  two public keys embedded in it (a current one and a spare), entirely offline. No phoning
  home, no machine binding: the licence is for a person, and a leaked one is revoked by a
  list shipped in the next update.
- **A trial:** a number of days from first run, kept in the state directory, tolerant of a
  clock set back (it never grows the remaining time).
- **Switched off.** A build-time setting decides whether the check runs at all. It is off by
  default, and with it off the app is fully unlocked and shows nothing about licences. With
  it on and no valid licence after the trial, playback still finishes the current set and a
  new set will not start; nothing is ever deleted or locked away.
- **A signer** as a separate small tool that is not part of the app: given a private key
  file and the fields, it writes a licence. Tests use a key pair generated inside the test.
  The embedded public keys are placeholders that verify nothing until the owner replaces
  them with their own.
- Check the signature crate's licence with `cargo deny check` before adding it.
- `docs/release/licensing.md`: how a purchase turns into a licence file (a payment provider's
  webhook calling one small function that runs the signer, or a hosted key service), what the
  owner has to choose, and how to switch the check on.

**Done when.** Tests: a good licence passes; a tampered one, an expired one, one for another
product, and one signed by an unknown key fail; the revocation list works; the trial survives
a clock set back; with the setting off no licence code path runs (a test of the default
build). ADR 0040.

#### RL-09 · Documents for counsel · M

**Do.** Under `docs/release/`, each marked at the top "DRAFT for review by a lawyer; not
legal advice; not in force":

- `eula-draft.md`. Terms other DJ software uses, in plain words: the user is responsible for
  having the rights to the music they play, and for any licence a public performance, a
  recording or a shared mix needs; the software must not be used to get round copy
  protection or to infringe; stems and other outputs are for use inside the app; business
  users indemnify; no warranty beyond the law's minimum. Quote nothing from other vendors'
  agreements.
- `privacy-draft.md`. What is true, checked against the code: the app sends nothing anywhere
  except an update check when the owner has switched updates on; the library, ratings and
  sung words stay on the Mac; the website will collect an email and payment details through
  the payment provider.
- `terms-of-sale-notes.md`. A 14-day refund as the simple default; what a payment provider
  that acts as merchant of record takes care of (tax, the EU right of withdrawal).
- `questions-for-counsel.md`. The list in `plan.md` section 8, each with the facts gathered:
  the Beat This! note verbatim from the manifest; the stem-mixing patent numbers as reported
  (US 10,887,033; 11,216,244; 11,347,475; 12,461,704; to be verified); how AAC is decoded
  after RL-01; what the personal and sellable builds contain; that most commits carry an AI
  co-author line; that the repository is public with no licence file; the key-notation
  question; the export classification facts (signatures for licences and updates, HTTPS for
  update checks only); what happens to sung words (ADR 0042).
- `repository-licence-options.md`. The two paths the owner is choosing between, with what
  each means for a product sold later: keep the source public under a licence that reserves
  commercial rights or under an open-source licence, or make the repository private. It
  states the present position (public, no licence, so no permission is granted to anyone,
  and the history is already public) and what to do on each path. It recommends nothing.

Put no licence file in the repository and change nothing about its visibility.

**Done when.** The five documents exist, each fact in them traceable to the code or to a
source in `plan.md` section 11, and FIN-01 links them.

#### RL-10 · The door for other sources; the website kit · S

**Do.**
- `docs/release/music-sources.md`: what in the code assumes local files (the decoder, content
  hashing for identity, analysis ahead of playback, stems on disk), what a streaming source
  would need from a provider (decoded audio available ahead of time for analysis, permission
  to mix and to process), and which kinds of service offer a DJ integration programme.
  A note, not a design. Where a module could take a source behind a trait at no cost today,
  say so; change no code unless it is a rename.
- `site/`: a small static page as a starting point for the owner's website (what it is,
  system requirements, download, the privacy and licence links), with placeholders where the
  name, price and links go, and no claim about how it sounds. Nothing is deployed.

**Done when.** Both exist; the page passes an accessibility check and loads no third-party
resource.

#### RL-11 · The sellable build proves itself · M

**Do.** One command, `scripts/release --dry-run`, that fails loudly if any of this is false:

1. It was built with default features: no research manifest entry, no research weight file
   in the bundle (ST-01), no AAC decoder in the dependency features (RL-01).
2. The bundle contains the notices (RL-03), and every shippable model has its provenance
   record and licence text beside it (RL-02).
3. "camelot" appears nowhere in what ships (RL-04).
4. The API needs its token (RL-05).
5. The licence check and the updater are off (RL-07, RL-08) and no key or secret is inside.
6. `cargo deny check`, `npm run licenses` and `npm run audit` pass.
7. `scripts/perf` passes its budgets with this build.
8. The fixture gates pass with this build (stemless forms only), and the real-set aggregate
   for it is recorded (ST-06).

CI runs steps 1 to 6 on every push.

**Done when.** The dry run passes on the dev Mac and its output is in
`docs/acceptance/m10.md`; flipping any one condition in a test makes it fail.

#### FIN-01 · Acceptance, hand-over · M

**Do.**
- `docs/acceptance/m10.md`, complete: the baseline against the final numbers for transitions
  (per-transition gates, V1 to V8, at three styles, both builds), performance (every budget),
  the show (frames looked at, budgets, accessibility), the release dry run; what each ticket
  measured; everything under "Not met" with its cause.
- `AGENTS.md`: the command table (bench, perf, app, release, the research build, eval with
  styles), the rules that changed, the layout. `docs/architecture.md` brought up to date.
  `docs/backlog.md`: what M10 closed removed, what it opened added.
- `docs/m10/handover.md`, written for the owner, short, in this order:
  1. What to run to see and hear it (`scripts/console --research`), and what changed.
  2. The listening pack and the listening checklist; how ratings feed the report.
  3. The visual checklist.
  4. The owner-only list of `plan.md` section 8, each item with the file that was prepared
     for it and the exact next step.
  5. What was not met, plainly.
- Never write that it sounds or looks good.

**Done when.** `main` is green; the hand-over exists; every "Done when" in the six files is
either met and recorded, or listed under "Not met".
