# ADR 0040: The app bundle, updates and the licence file

Status: Accepted (2026-12-03): the app bundle (RL-06), signing, notarization and updates
(RL-07), and the licence file (RL-08). Amends ADR 0021 (who opens the folder picker) and uses
ADR 0019's token. Amended the same day (owner request): both builds are the same app; the
personal one is never distributed ("Two builds, one app", below).

## Context

The product was a command line and a script (`scripts/console`). Buyers will not run a
script, and a folder chosen in a native open panel is allowed by macOS without a privacy
prompt, where a path typed into a web page is not. The console is a web page drawn with
WebGL2 (ADR 0031), served by the engine (ADR 0018). The engine is a Rust program that must
never stop playing because of anything around it. The sellable build targets macOS 26 and
later on Apple Silicon (`docs/m10/5-release.md`).

The owner wants to be able to sell the app one day, by direct download from their own website
with a licence key, with everything prepared and switched off until wanted
(`docs/m10/5-release.md`). Payment, keys and hosting are the owner's (`docs/m10/plan.md`
section 8); nothing here needs an account, and no real key is made.

## The app bundle (RL-06)

**A thin shell, the engine as a child.** The app is a small Swift program (`app/Sources/`,
built with `swiftc` by `scripts/app`; no Xcode project) and the unchanged `dj` engine beside
it in `Contents/MacOS/dj-engine`. The shell starts `dj-engine serve` and shows the console the
engine serves in a `WKWebView`. Audio stays in the engine process, which the shell's windows,
web views and menus cannot stall. The shell holds no state of its own beyond a window frame
and the port it used last.

**WebGL2 in `WKWebView`: proved first.** `app/probes/webgl2.swift` opens a window with a
`WKWebView` that draws a full-window WebGL2 shader. On the development Mac (macOS 27.0.1)
it made a WebGL2 context on the "Apple GPU" renderer. Its frame rate could not be measured
from this session: the screen was locked, the page reported `visibilityState: hidden`, and a
hidden page gets no animation frames (correct behaviour). The same rendering code passes the
show's frozen frames in Playwright's WebKit (below), so the shape stays the web view; the frame
rate in the app is on `docs/ui/visual-checklist.md` (run the probe with the screen on). If it
proves inadequate, the fallback is the one the ticket names: the shell starts the engine and
opens the default browser.

**The engine's lifetime.** The shell starts the engine with `posix_spawn` in a process group
of its own, with only standard input, output and error inherited. Standard input is a pipe the
shell holds; `dj serve --quit-when-stdin-closes` ends the set when it closes and then ends its
group, so the engine and its analysis workers stop when the app quits and also when the app
is killed. Quitting the app (the menu, closing the console's window, SIGTERM) closes the pipe,
waits up to six seconds, then sends SIGCONT and SIGTERM to the group, then SIGKILL. When the
engine exits, the shell first sends SIGKILL to the group while the group's leader is still
unreaped (so the group id cannot have been reused), then reaps it. If the engine dies on its
own, the window says so in plain words with the last lines of its log, and offers Restart
(which resumes the saved set) or Quit. The shell ignores SIGTERM and SIGINT (it takes them
through dispatch sources) and an ignored signal is inherited, so it resets both to their
defaults for the engine (`POSIX_SPAWN_SETSIGDEF`); without that the engine and its workers
ignored the SIGTERM that ends them. When standard input closes the engine first ends its
workers (ignoring SIGTERM itself for that moment): if the app was killed, the engine's next
print to the dead pipe panics, and nothing after it would run. Then it saves the set, and only
then waits for a stem separation to stop. All three were found by the personal app's check,
whose beat model keeps workers busy longer than the check waits.

**The token stays in two processes.** The engine makes its token (ADR 0019) and prints it on
its standard output, a pipe only the shell reads. The shell removes `DJ_API_TOKEN` from the
engine's environment so it never comes from one, never logs the token (lines that name it are
left out of `app-engine.log` beside the engine's state), and gives it to the page by a
`WKUserScript` that runs before the page's own scripts, only when the page's origin is the
engine's (`http://127.0.0.1:PORT`), and puts it in the tab's session storage, where
`ui/src/api/token.ts` already looks. It is in no argument, environment variable, file or
address bar. The display window opened by the console (`window.open`) gets it in its address,
inside the same process, and the page moves it out at once. The web view navigates only to the
engine's origin; any other link opens in the person's browser.

**The port.** Any free port on 127.0.0.1, chosen by the shell; the shell tries the port it
used last first, because the console keeps its settings in local storage per origin, and a new
port every launch would forget them. If the port is taken between choosing and binding, the
shell tries once more on another.

**The folder picker.** The page asks the shell through one message handler, `djShell`
(`ui/src/host/shell.ts`), answered with a reply: `{op: "pickFolder"}` opens an `NSOpenPanel`
and returns the chosen path, and the console sends it to the engine by path
(`POST /v1/library/folder`). Only the engine's own page, in its main frame, may ask. In a
browser nothing changes: `POST /v1/library/pick` still opens the engine's own dialog (ADR
0021). File > Choose Music Folder… does the same from the menu. The panel runs from a run-loop
timer, not from a block on the main dispatch queue: such a block holds that queue for as long
as the panel is open, and the engine's output and signals queue behind it (found while testing).
Whether macOS then lets the engine (a child of the app) read a protected folder without a
prompt is part of the first-launch matrix (RL-07), which needs a signed build to mean anything.

**Menu.** About (version, build number and commit; "Personal build — not for distribution"
in the personal app), Check for Updates (disabled unless updates are configured,
RL-07), Choose Music Folder…, Open Display, the standard editing commands (so text fields take
⌘C and ⌘V), full screen, and Help > Licences (the bundle's `THIRD-PARTY-NOTICES`).

**The bundle.** `Contents/MacOS/<name>` (the shell) and `dj-engine`; `Contents/Resources/ui`
(the built console), `Resources/models` (only entries with `ship = "yes"` in
`models/MANIFEST.toml`, each checked against its hash, with their licence texts and the
manifest beside them; today that is the mel front end only, so the app analyses with the DSP
tracker until counsel clears the beat model, RL-02), and `THIRD-PARTY-NOTICES`. The
`Info.plist` names the product from `dj_core::PRODUCT_NAME`, sets macOS 26.0 as the minimum and
arm64 only, allows local networking, and carries usage descriptions for folders in Documents,
Desktop and Downloads and on removable and network volumes. Playing audio needs no usage
description and the app never records, so there is none for the microphone. The bundle
identifier defaults to `local.<name>.app` until the owner chooses a name (`DJ_BUNDLE_ID`).

**State.** `$DJ_HOME`, else `~/Library/Application Support/` and the bundle's
`DJStateFolder`: `dj` for the sellable app, where `crates/dj-cli/src/paths.rs` puts it too, so
that app is the same engine with the same library, set log and ratings as the command line;
`dj Personal` for the personal app. The shell hands the engine that folder as `DJ_HOME`. Starting the app and quitting it without choosing music
leaves a library the command line made byte for byte unchanged (`scripts/app-check`).

**The sellable configuration by default.** `scripts/app` builds the engine with default
features, refuses `--features`, `--research` and `CARGO_BUILD_FEATURES`, refuses a binary that
contains any research-only model's hash (ADR 0024), and refuses a finished bundle that fails
`scripts/release --check`.

**Two builds, one app** (owner request, 2026-12-03: "they should both be the same").
`scripts/app --personal` builds the personal build (ADR 0024) as the same app: the same shell,
the engine with `research-models`, a `config.toml` that allows research-only models, the Beat
This! weights and htdemucs inside, named "<name> Personal" with the bundle identifier
`<id>.personal` and its own state folder, so the two sit side by side. It is ad hoc only
(`--sign` is refused), its updates are off whatever the environment says (empty feed and key,
and the shell never starts Sparkle in it), and `scripts/release` refuses it: by option, and by
the wall it runs on the bundle before the disk image (ADR 0024 lists the checks). It is never
signed for distribution, never in a disk image, never uploaded. `scripts/console --research`
stays for development (live UI editing, synthetic tracks). It signs ad hoc with the hardened runtime
and an empty entitlements file (`app/entitlements.plist`): audio output needs none, the web
view's JIT runs in WebKit's own process, and nothing may attach a debugger.

**Main-thread work.** The shell sends work to the main thread through the main run loop
(`onMain`, `later`), never as a block on the main dispatch queue: a block there that opens a
nested run loop (the folder panel, the wait while quitting) stops that queue until it returns,
which hung the panel and an update's quit. Handlers that run on a global queue are marked
`@Sendable`, or Swift 6 treats them as main-actor code and traps.

**WebKit in the tests.** Playwright runs `console.spec.ts` and `showscreen.spec.ts` in WebKit
as well as Chromium; CI installs both browsers, and type-checks the shell.

## Signing, notarization and updates (RL-07)

**Signing (RL-07).** `scripts/app --sign IDENTITY` signs inside out with the hardened
runtime: Sparkle's `Autoupdate` and `Updater.app`, the framework, the engine, the app; a secure
timestamp with a real identity, none ad hoc. The engine and the shell of a Developer ID build
have an empty entitlements file. An ad-hoc build cannot do that: an ad-hoc signature has no
Team ID, and the hardened runtime's library validation refuses a framework whose Team ID
differs from the process's, so the ad-hoc shell alone carries
`com.apple.security.cs.disable-library-validation` (`app/entitlements-adhoc.plist`; found
when the first ad-hoc build with Sparkle would not start). An ad-hoc signature's designated
requirement is its cdhash, which changes with every build, and Sparkle installs an update only
if the new app meets the old app's requirement (found by the update check: "Code signature of
the new version doesn't match the old version"), so the ad-hoc app is signed with the
requirement `designated => identifier "<bundle id>"`. A Developer ID build keeps Apple's
requirement (its certificate and Team ID). Ad-hoc builds never leave the Mac that made them.
`scripts/release` builds the app and a disk image; with `DJ_SIGN_IDENTITY` (a
"Developer ID Application" identity found in the keychain) and `DJ_NOTARY_PROFILE` (a stored
`notarytool` profile, checked before building) it signs, signs the image, submits it with
`notarytool --wait`, staples, validates the staple and assesses the image and the app inside it
with `spctl`. Without them it stops after the ad-hoc build and image and prints what is missing
and the owner's next steps; one without the other is refused.

**Updates (RL-07).** Sparkle 2.10.1 (MIT; bsdiff and SUSignatureVerifier BSD-2-Clause,
sais-lite MIT, ed25519 Zlib; read at the source, in `THIRD-PARTY-NOTICES` section 5), fetched
by `scripts/fetch-sparkle` and checked against the release's SHA-256, copied into
`Contents/Frameworks` with its arm64 code only and without its XPC services (they serve
sandboxed apps). The feed's URL and EdDSA public key are `SUFeedURL` and `SUPublicEDKey` in the
bundle's `Info.plist`, empty unless `DJ_UPDATE_FEED_URL` and `DJ_UPDATE_PUBLIC_KEY` are set
when building. Empty: the updater is never started and Check for Updates is disabled.
Automatic checks are off in every build (`SUEnableAutomaticChecks` false), so a configured
build asks the network only when the person chooses Check for Updates. The private key is the
owner's, made with Sparkle's tools and kept in their keychain (`docs/release/updates.md`);
`crates/dj-cli/tests/no_secrets.rs` fails on a tracked key file or private-key header and on
a non-empty default feed or key. The shell lets Sparkle install the way it does by default: an
update found is installed when the app quits (the delegate does not take the immediate-install
block). `scripts/update-check` proves it with two test builds and a throwaway key; build 1
must run from outside `~/Documents`, because Sparkle's installer and agent are processes of
their own that macOS will not let into a protected folder without asking the person.

## The licence file (RL-08)

**Built and switched off.** The check lives in its own crate, `dj-licence`, which the `dj`
binary compiles in only with its `licence-check` feature. No build enables it by default; with
it off the app is fully unlocked, shows nothing about licences, and carries none of the code
(`crates/dj-cli/tests/sellable_build.rs` reads the default build's dependency tree and the built
binary for it). The owner switches it on for the sellable build once they have keys
(`docs/release/licensing.md`).

**The format.** A text file between `-----BEGIN DJ LICENCE v1-----` and
`-----END DJ LICENCE-----`: product, licensee, major version, issue date, an optional expiry
(the last valid day) and an id, one `name: value` line each, then the Ed25519 signature in hex.
The signed bytes are the header and the fields re-serialised in a fixed order, so line endings
and spacing changed in transit (email) do not break a licence, while any change to a field
does. Unknown or repeated fields are refused. Ed25519 (`ed25519-dalek` 3, BSD-3-Clause, strict
verification) is small, fast, and needs no certificate machinery.

**Verification is offline**, against two public keys embedded in the build (a current one and a
spare, so the signing key can be rotated without invalidating licences sold), for this product
(`dj_core::PRODUCT_NAME`) and this major version. No phoning home and no machine binding: a
licence is for a person. A leaked or refunded licence is revoked by its id in a list shipped
with the next update. The embedded keys are empty placeholders: nothing verifies until the owner
replaces them with keys made offline. No private key exists in the repository; tests make
throwaway key pairs from fixed seeds, labelled test-only.

**The trial** is 14 days from the first run, kept in the state directory (`trial.json`: the
first run and the latest time seen). The time used is the latest time seen less the first run,
so a clock set back never gives days back. Deleting the file starts a new trial: the trial is a
courtesy, not protection, and a disk error never locks the app (an unreadable trial counts from
now).

**What a missing licence does** (with the check on, after the trial): the set playing finishes;
a new set does not start (choosing a folder, play and resume are refused with the reason, and a
set whose first tracks become ready is not started, before the old one would be stopped).
Nothing is deleted, encrypted or hidden. Audio first: the check never runs on the audio path
and never interrupts what is playing.

**The signer** is a separate binary, `dj-licence-sign` (`crates/dj-licence-sign`): it prints
the public key of a private key file (a 32-byte seed in hex) and signs licences. It is never
part of the app or the bundle.

**Adding a licence file, and seeing where it stands** (added after RL-08, 2026-12-03). The
engine is the only one that verifies: `GET /v1/licence` says whether the build checks a licence
and where it stands (licensed with the licensee, id, version and expiry; the trial with its whole
days left, rounded up; ended; and why a stored file was not accepted), and `POST /v1/licence`
takes a file's text (at most 16 KB), verifies it with `dj-licence` and stores it as
`licence.txt` (written beside it, then renamed) only when it verifies; a file that does not
verify changes nothing, so a good licence is never replaced by a bad one. Both need the API
token, since a licence names a person. `dj-server` knows only a `Licensing` trait; the `dj`
binary hands it one only with `licence-check`, so without the feature the endpoint answers
`checked: false` and refuses a file, and still no licence code is in the binary. The app's menu
gains Add Licence File… (a file panel, the text sent to the engine, the answer in an alert) and
About gains the licence line, both only when its Info.plist says `DJLicenceCheck = on`, which
`scripts/app --licence-check` writes (the option builds the engine with the feature; every
other feature is still refused). Health in the console shows the same line and takes a file
through the page's own file input (the shell answers WebKit's open-panel request); it shows
nothing when `checked` is false. `scripts/release --licence-check` is refused while
`dj_licence::PUBLIC_KEYS` are the placeholders, since no licence could ever verify.

## Consequences

- The shell is about 1,000 lines of Swift and depends on Sparkle only; the engine is unchanged
  except for `--quit-when-stdin-closes`.
- `scripts/app-check` (`--personal` for the personal app) proves on the development Mac that
  the app starts, a folder chosen in
  the native panel plays through a transition (silent device), quitting leaves no process,
  and killing the app outright stops the engine and its workers. The panel's choice in that
  check is made by `DJ_APP_TEST_PANEL_FOLDER`: the panel opens on the folder and is answered as
  if Open were pressed with nothing selected (`NSApp.stopModal(withCode: .OK)`; the panel's own
  `ok:` is not implemented for the out-of-process panel). A person choosing in it is on the
  visual checklist.
- The app analyses with the DSP tracker until a beat model may ship.
- `ed25519-dalek` 3 and its dependencies (`curve25519-dalek`, `ed25519`, `signature`,
  `subtle`, `zeroize`, `fiat-crypto`; BSD-3-Clause, MIT/Apache-2.0) are in the workspace but
  not in the default `dj` binary; `cargo deny check` passes. The third-party notices list the
  crates a build with the check adds, each marked "Only in a build with the licence check", so
  one file serves both builds and the bundle carries the same notices either way.
- Switching the check on is a build flag (`--features licence-check`) plus the owner's two
  public keys in `dj_licence::PUBLIC_KEYS`; `docs/release/licensing.md` gives the steps and how a
  purchase becomes a file.
- `scripts/app-check` part 4 proves both builds: without the check the app says and stores
  nothing about licences even when handed a file; with it the trial's days are shown and a file
  handed in as Add Licence File… does (`DJ_APP_TEST_LICENCE_FILE`) reaches the engine and is
  refused there (signed by a throwaway key), leaving nothing stored. A good licence's path is
  proven in `dj-cli`'s unit tests with keys made in the test.
