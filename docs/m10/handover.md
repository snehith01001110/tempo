# M10 hand-over

For the owner. M10 is done with a "Not met" list. The numbers are in
`docs/acceptance/m10.md` ("Summary" at the top); this page says what to do with them. Nothing
here says anything sounds or looks good: the software measured, and only your ears and eyes
can judge.

## 1. See and hear it

```
scripts/fetch-models --set research      # once: the research-only splitter's weights
scripts/console --research               # the personal build; choose the music folder in the console
```

State goes to `target/console` (add `--real` for `~/Library/Application Support/dj`). The
sellable build is `scripts/console` without `--research`; the app is `scripts/app` (sellable)
or `scripts/app --personal`, both listed in `AGENTS.md`.

What changed since M9:

- **Transitions.** 19 kinds of transition played in the final runs, against 6 at the baseline, each with parameters, and the planner
  keeps a memory of what it just played. New: stem techniques (drums bridge, part swap,
  acapella bridge, vocal-safe blend), mashup passages, tease and recall, loop-in, echo hold,
  reverb wash, roll into a drop, reset, half and double time. Every transition is rendered and
  checked before it plays, and repaired if it fails (audition). Exits wait for a hook or a
  sung line to end. Echo-outs were 55 % of transitions at the M10 baseline; they are 39 % now.
- **The style slider** (0 regular to 1 funky) changes how long a song plays (about 70 % of a
  song at 0, 45 % at 1), how many big moments play, and which techniques are offered.
- **Links.** Songs are chosen by a shared title word, a deliberate double, an era, a key lift
  or a contrast when that costs the transition nothing.
- **Real music, seeds 1 to 5:** 455 to 471 of 480 transitions meet every gate in each of six
  runs (two builds, three styles), against 436 of 480 at the baseline.
- **The show.** The console is one screen: the music as a landscape, the DJ's choices as short
  moments in it, controls that appear on input and fade, and an inspector with the numbers.
  Library, set log and health slide over it. "Open display" gives a clean feed for a second
  window.
- **Performance.** On the 12-song bench set a set starts 18 to 20 s after you choose a folder
  nothing has analysed yet (200 s at the baseline), and analysis carries on behind it. Playing
  memory without stems went from 725 MB to 353 MB steady at PF-04, but measured 429 to 449 MB
  at hand-over (budget 400); separation runs in the background in about 1.5 GB.
- **A sellable build exists, switched off:** the app bundle, a disk image, signing and
  notarization scripted, updates and the licence file built but off, notices, a licences
  screen, a token on the API, and `scripts/release --dry-run` that proves the bundle is the
  sellable build.

## 2. Listen, rate, and how ratings feed the report

- **The listening pack** is made by `scripts/listening-pack` (the command is in `AGENTS.md`).
  A copy was made on your Mac at `target/listening/` in the sound lane's worktree: 87 clips,
  per technique and per link kind the best, median and worst by score, plus before and after
  clips of the same pair of songs. Open its `index.html`; tick and note each clip there or in
  `sheet.txt`. It names your songs: it stays under `target/` and is never committed.
- **The listening checklist** is `docs/listening-checklist.md`, section "M10": each item says
  what to listen for and which clip or technique it is about.
- **Rate in the console.** Thumbs up or down on each transition, with a reason. Ratings and
  what was played are kept in the state directory (`transitions.jsonl`, `feedback.jsonl`).
- **The report:** `cargo run --release -p dj-cli -- feedback report --state-dir target/console --out target/feedback`,
  then open `target/feedback/report.html` (approval per technique, reasons, blind spots).
- **The benchmark:** create `~/.config/dj/feedback-home` with one line naming that state
  directory (or set `DJ_FEEDBACK_HOME`), then `scripts/feedback-replay` replays every rated
  transition through the current build. From then on every planner change is committed with
  the benchmark before and after (`AGENTS.md`, "Feedback benchmark").
- **No feedback log existed during M10**, so the benchmark never ran: no M10 change was
  checked against your ratings. A thumbs-down with a reason is how a "Not met" item below gets
  reopened.

## 3. Look at the show

`docs/ui/visual-checklist.md`, the sections marked M10 (the show, SH-04 to SH-11, the app,
the licences sheet). The frozen frames the checks name are written by
`npx playwright test e2e/proof.spec.ts e2e/mockups.spec.ts` in `ui/` (after `npm run build:kit`)
into `ui/test-results/screens/`; `#/mock` in a kit build shows all 71 states of the show.
Look at it live too: `scripts/console --research`, then a few transitions with the console
open and with the display window on a second screen.

## 4. What only you can do (`plan.md` section 8)

| What | Prepared | Next step |
|---|---|---|
| Listen and rate | The listening pack, `docs/listening-checklist.md`, ratings in the console | Section 2 above |
| Look at the show | `docs/ui/visual-checklist.md`, the frames and `#/mock` | Section 3 above |
| Confirm the music folder | `~/.config/dj/eval-music` (one line, on this Mac only), read by `scripts/eval-real` | Check that its line names the folder you mean; fix it if not |
| Name the ratings folder | `scripts/feedback-replay` reads `~/.config/dj/feedback-home` or `DJ_FEEDBACK_HOME` | Create the file with one line: the state directory you rate in (e.g. this checkout's `target/console`) |
| Apple Developer Program, Developer ID certificate, notary profile | `scripts/release`, `docs/release/first-launch.md`, `docs/release/updates.md`, `app/entitlements.plist` | Join; make the certificate; `xcrun notarytool store-credentials "<profile>" --apple-id <id> --team-id <team id>`; then `DJ_SIGN_IDENTITY="Developer ID Application: …" DJ_NOTARY_PROFILE=<profile> scripts/release`, and walk the first-launch matrix in `docs/release/first-launch.md` |
| A lawyer's answers | `docs/release/questions-for-counsel.md` (every question of section 8), `eula-draft.md`, `privacy-draft.md`, `terms-of-sale-notes.md`, `repository-licence-options.md`; `models/MANIFEST.toml` and `models/licenses/` (provenance of each model) | Send the question list and the drafts; record the answers beside the questions |
| Clear the product name | One constant: `dj_core::PRODUCT_NAME` (`crates/dj-core/src/lib.rs`) and `ui/src/product.ts` | Trademark search; then change both and run the tests; the state directory's rename is a backlog row |
| A stem vendor, or Spleeter's weights cleared | `docs/release/stem-vendors.md` (what to ask AudioShake, zplane, LALAL.AI, Music.AI, and Deezer); the seat for a licensed splitter (ADR 0045) | Ask for quotes and terms with that note |
| Payment provider, licence keys, refund policy | `docs/release/licensing.md`, `crates/dj-licence-sign`, `crates/dj-licence`, `docs/release/terms-of-sale-notes.md` | Follow "What the owner has to do, in order" in `licensing.md`: make the keys offline, put the public keys in the app, choose how a purchase becomes a file, then `scripts/release --licence-check` |
| Host the website, the model mirror and the update feed | `site/` (one page, placeholders to fill), `docs/release/models-mirror.md`, `docs/release/updates.md`, `scripts/fetch-sparkle` | Upload the files `models-mirror.md` lists and set `DJ_MODELS_BASE_URL`; make the update key and feed as `updates.md` says and release with `DJ_UPDATE_FEED_URL` and `DJ_UPDATE_PUBLIC_KEY` |
| The repository's licence and visibility | `docs/release/repository-licence-options.md` (three paths, no recommendation) | Decide with counsel |
| `dj bench` on a real 8 GB Mac | `scripts/perf-set`, `scripts/perf` | On that Mac: `scripts/perf --label 8gb`; results in `target/perf/<date>-8gb/` |
| Unplug a sound card mid-set | `docs/listening-checklist.md` (the unplug item and the output-switch item); the simulated loss passes (GW-06) | Play a set through the interface, unplug it, plug it back, as the items say |
| Send the Signalsmith `reserve` patch | `docs/backlog.md` (row "Upstream a `reserve`"), ADR 0013 | Write to the Signalsmith Stretch project from your account |

## 5. What was not met

Plainly; causes and numbers are under "Not met" in `docs/acceptance/m10.md`.

- **The 95 % target** is met by four of the six real-music runs. The personal build at
  styles 0.5 and 1 has 455 of 480 each (94.8 %), one short. Mostly one quiet, beatless song
  that fits nothing and is left to a set's end, and big moments whose first bar measures just
  under its gate.
- **Variety on real music:** the most used technique is over 40 % at styles 0 and 0.5 (48 to
  51 % at 0); the same technique still runs three times in a row in every style; the poorest
  stretch of 20 transitions has 4 families at styles 0 and 0.5 (gate 5). One set of 30 meets
  every set gate.
- **Stems:** used in 36 to 38 % of transitions at style 0.5 and 1 (gate 40 %). Mashup
  passages: 7 in 960 transitions (the aim is one in ten where a pair exists). Drop swap and
  double drop never played on your music; they are proven on the test tracks only.
- **19 big moments in 2,880 transitions do not land** (S16), 12 of them into one song.
- **Audition and the final audit disagree** on about 10 transitions in 480.
- **Performance:** four decks with stems and effects take 39 to 42 % of the audio block's
  time at worst (budget 25 %); that is worse than the 30 % recorded on 3 December, and the
  cause was not found. No underrun: the output ring stayed full. Playing memory is 429 to
  449 MB steady (budget 400; it was 353 at PF-04). Start-up at 5,000 tracks is 5.9 to 6.4 s
  (budget 5). Analysis runs at 6.2 tracks a minute with the full model (budget 8).
  `scripts/perf` takes about 40 minutes (budget 15). Replan time and warm start at 107 tracks
  were never measured.
- **The release dry run** passes every step on what the build is, except those performance
  budgets.
- **Not built:** sung words (Whisper missed its bars); per-stem notes; drums from our own
  split; SCNet as a second splitter; the show does not draw a reverb's tail after the fader
  or a spin-back's backward part.
- **Not shown:** a licence that verifies through the app (needs your keys); signing and
  notarization (need your account); three green CI runs in a row (lanes kept cancelling each
  other's runs).
- **Bugs found at hand-over, not fixed** (backlog): `scripts/eval-real --style 0` reads the
  `0` as a seed list (write `--style=0`); `scripts/release --dry-run --out <relative dir>`
  reports its npm and fixture steps as failed although they pass (leave `--out` at its
  default).
