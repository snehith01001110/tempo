# M10 tickets 2: what the software hears, and stems in two builds

Read `plan.md` first. AN tickets add what a DJ knows about a song. ST tickets give the software
the song's parts, in a personal build and in one that could be sold. File references are to
commit e866fb9.

## What a DJ knows about a song, and where it will come from

| Knowledge | Today | After M10 | Source |
|---|---|---|---|
| Beats, bars, phrases | yes | unchanged | beat model, ADR 0007 |
| Level per beat, low band per beat | yes | plus mid and high bands | AN-01 |
| Which bars repeat which | computed, thrown away | stored | AN-01 |
| Drums present; first beat | weak on real music | from the drum stem, else from our own percussive split | ST-04, AN-03 |
| Where the vocal sings; line ends and gaps | never | per beat, with lines | AN-03: the vocal stem (personal build), Apple's activity analysis (sellable build, macOS 27), else unknown |
| Hooks | never | yes | AN-04 |
| Builds, drops, breakdowns | never | yes | AN-02 |
| Key | exact on about 30 % | a key with an honest confidence; notes per beat | AN-05 |
| What the song is called, who by, when | partly (tag hints) | title words, artist, year, genre | AN-06 |
| What it sounds like next to the others | a provisional energy number | a sound character | AN-06 |
| What is sung | never | words with times, if the spike measures up | AN-07 |

Every item has an "unknown" state, and every technique that needs an item has a fallback that
does not. Analysis stays deterministic: the same file and settings give the same output. Each
ticket that changes the analysis output bumps the analyzer version.

**Splitters, as researched on 2026-12-03** (sources in `plan.md` section 11):

- `htdemucs` stays the personal build's splitter: it already runs on rten (35 s a song,
  0.92 GB). Its weights are research-only.
- SCNet is the one to trial against it: about 2 dB better on vocals in a 2026 comparison, the
  fewest artefacts of the four models tested, and half the damage to drum attacks of
  BS-RoFormer. Whether its graph runs on rten is untested. Its weights are trained on the
  same restricted dataset, so they are research-only too, whatever label they carry.
- Nothing open is clean for sale. Spleeter is the only open model with a plausible paper
  trail (trained on Deezer's own data; its paper says the models are MIT, its README says
  only the code is); its quality is analysis grade and a person has to clear it.
- Apple's Music Understanding framework (macOS 27) reports, over time, how active the vocal,
  drums, bass and other are. It gives no audio. That is enough for vocal-aware mix points.
- Training our own from scratch on licensed data is the durable answer if no vendor deal
  works: an SCNet-class model is within reach of a small team, real multitrack vocals must be
  bought, and it is a project of its own (not in this plan).

## A. Analysis

#### AN-01 · Band levels per beat, stored repetition, a fuller mix map · M

**Do.**
- **Three bands per beat.** Beside loudness and the sub-150 Hz bass level, store each beat's
  level in the three bands the engine's EQ splits at (250 Hz and 4 kHz), so the predictor can
  model an EQ kill or a filter exactly as the engine will apply it (backlog: "model the effect
  of EQ kills and filter sweeps").
- **Keep the repetition.** The bar-to-bar similarity computed in
  `crates/dj-analysis/src/structure.rs` is discarded after sections are found. Store its
  result compactly: for each bar, the id of the group of bars it repeats and how closely.
  AN-04 and TX-08 need it.
- **Surface the unread fields.** The mix map already stores, per point, drums before and
  after, pitched content after, low-band level after, and per track the intro kind, where
  drums start and the ending kind. Make sure each is correct on every fixture (tests against
  the truth files) so TX-05 can rely on them.
- **Four-bar points.** They are computed and filtered out before the planner
  (`crates/dj-planner/src/templates.rs`, where phrase points are selected). Keep them
  available, marked as half-phrase points; TX-02 decides which techniques may use them.

**Done when.** Fixture tests: band levels match levels measured from the fixture's own stems
through the same crossover within 1 dB; repetition groups match the fixture's section plan
(the same section label gives the same group in at least 90 % of bars); every surfaced field
agrees with truth. Schema golden files regenerated deliberately.

**Touches.** `crates/dj-core/src/analysis.rs`; `crates/dj-analysis/src/describe.rs`,
`structure.rs`, the mix map module; `schemas/`.

#### AN-02 · Builds, drops, breakdowns; section roles against truth · L

**Do.**
- **Events,** from signal features, no model:
  - *Breakdown:* inside the song's body, at least 4 bars where the drums or the low band are
    absent (from the drum and bass stems when present, else from the percussive split and the
    low band).
  - *Build:* at least 2 bars, ending on a phrase boundary, over which onset density or
    spectral centroid rises steadily while the low band is absent or falling.
  - *Drop:* a downbeat where the low band returns and the level reaches the body level, after
    a build or a breakdown. Its strength is the rise.
- **Sections labelled** intro, verse, hook, bridge, breakdown, build, drop, outro, each with a
  confidence, replacing "high" and "low" against the median (TR-08's unfinished half). Hooks
  come from AN-04; until then a section is "verse or hook".
- **Test what the planner relies on.** The fixture specification already labels hooks, builds
  and drops (`crates/dj-fixtures/src/spec.rs`). Test events and roles against it (backlog:
  "section roles are heuristic and untested").
- Where a feature has no truth on real music, do not tune it by guesswork: report aggregate
  counts on the real set (tracks with at least one drop, builds per track) and add the
  question to the listening checklist.

**Done when.** On fixtures: every drop within one beat of truth; builds and breakdowns within
one bar; at most one false drop in ten fixtures; section roles agree with truth for at least
90 % of sections. ADR 0032.

#### AN-03 · Vocal activity and vocal lines, from whichever source the build has · L

**Do.**
- One interface, "activity source", with a grade and a provenance id, giving per beat how
  active each of vocals, drums, bass and other is (0 to 1). Three implementations:
  1. **From stored stems** (ST-04): the stem's level against its own body level.
  2. **From Apple's analysis** (ST-06 builds the bridge): activity values as the framework
     reports them, resampled to beats.
  3. **Our own split** (TR-07's `hpss`): a harmonic and a percussive part by median
     filtering, giving drums present and a low band. It gives no vocal activity; do not
     pretend it does. Always available.
- From vocal activity: **vocal lines** (start and end, snapped to beats) and the gaps between
  them; each mix point gains "vocal just ended", "vocal starts within N beats", "inside a
  line".
- Fill `vocal_activity` per section (`add_vocal_activity` exists and is never called) and the
  per-beat track. Record the source in the analysis provenance. A track's activity is
  computed once per source and cached; it is not recomputed when macOS updates.
- "Has a beat" (found weak on real music in M8: 27 of 84 real tracks had no section marked as
  having a beat) derives from the drums activity when a source provides it.
- The audit computes S6 and S11 from this (GW-03 prepared it).

**Done when.** On fixtures, using each fixture's exact vocal stem through source 1: every
vocal line's start and end within one beat of truth. With source 3 only, vocal fields are
"unknown" and every test of the stemless path still passes. On the real set with stems:
aggregate only (share of tracks with vocals found; median lines per track).

#### AN-04 · Hooks · M

**Do.** A section's hook score = how often its bars repeat (AN-01) × how much of it is sung
(AN-03; without vocal data use 0.5 for every section, so repetition and level decide) × its
loudness percentile within the song. The highest-scoring repeating group is the hook. Store
each hook occurrence (start bar, length), the first and the last, and the strongest 4 to 8
bars inside it (the part a tease would play).

**Done when.** On fixtures with labelled hooks: at least 90 % of hook sections found with the
start within one bar; a fixture without a hook reports none. Without vocal data the fixture
result is reported separately (it may be lower; record the number).

#### AN-05 · A key that can be trusted, and notes per beat · L

**Why.** Key detection is exact on about 30 % of tracks, and the planner prices an unknown key
as a likely clash, which pushes it away from blends. Mashups do not need a key name at all:
they need the notes.

**Do.**
- **Notes per beat.** For each beat a 12-bin pitch-class profile of the harmonic part (drums
  removed by the percussive split), and, when stems exist, one for the vocal stem and one for
  bass plus other. Stored compactly (one byte per bin). TX-07 compares these directly.
- **A better key,** in this order, measuring after each step and keeping it only if it helps:
  estimate the tuning offset before folding to pitch classes; compute the profile from the
  harmonic part only (and from bass plus other when stems exist); weight bass notes; decide
  major or minor from the bass and the third; report confidence as the margin between the
  best and second-best key.
- **Measure on real music without naming it.** If at least 30 files in the test folder carry
  a key tag, report agreement with the tags as an aggregate (exact, and exact-or-compatible:
  same, relative, or a fifth apart). Tags are another program's opinion, so this is a
  reference, not truth.
- **Check the model option, time-boxed to half a day** (backlog, key follow-up 2): for each
  permissively licensed key model (OpenKeyScan, MusicalKeyCNN and whatever else is current),
  read the weights' licence and the training data's terms at the source. Adopt one only if
  both are clean, it runs on rten, and it beats the improved method on the fixtures; record
  the finding either way in ADR 0004's follow-up.
- The planner's use of confidence (how an unsure key is priced) is TX-01's.

**Done when.** The 24-key fixture suite still passes. On fixtures, exact-key accuracy is
reported before and after. On the real set, if tags allow: exact-or-compatible agreement of at
least 70 % (TR-05's unmet target), or the number reached and what limits it. No tonal track
returns "none".

#### AN-06 · Tags, title words and a sound character · M

**Do.**
- **Tags.** Read title, artist, album artist, year, genre, and any BPM or key tag, for every
  supported format; store them with the track (ADR 0011 already takes tag hints). Missing
  tags are "unknown"; the file name is not parsed for anything but a fallback title.
- **Title words.** A normalised word list per title: lower case; brackets and what follows
  "feat.", "remaster", "edit", "version" removed; common words dropped (a short stop list per
  language in `dj_core`, English first). TX-11 links songs by them.
- **Sound character.** A vector of about 16 numbers from features the analysis already has:
  tempo (folded to one octave), share of energy in each band, percussive share, drum density,
  dynamic range, body level before normalisation, vocal share (when known), how fast the
  harmony changes, swing, intro length, tonalness. Stored raw; the planner scales them across
  the library it is choosing from. It replaces the provisional energy number in selection
  (TX-10) and gives "sounds like" and "contrast".
- These are identity and planner inputs, not analysis parameters: they do not key the cache
  beyond the analyzer version.

**Done when.** Tests on the tagged MP3 fixtures (extend `scripts/make-mp3-fixtures` with tagged
files if needed); character vectors of two renders of the same fixture are identical, and
fixtures of different idioms are farther apart than two of the same idiom at different keys.

#### AN-07 · Sung words: a spike, then built only if it measures up · L

**Why.** Links by word ("…tonight" into a song called "Tonight") are the clever choices a
crowd notices. They need words with times. Speech models are unreliable on singing, so this
is measured before it is built.

**Spike.**
- Model: Whisper (code and weights MIT; read the licence at the source). Start with the
  `base` or `small` multilingual model. Runtime, in this order: rten (check its examples for
  a Whisper one), then a pure-Rust runtime with licences on the allow list. A C++ library
  through FFI is the last resort and needs its own ADR. `ort` stays banned.
- Run it on the vocal stem, only inside vocal lines (AN-03), in windows of up to 30 s, as a
  background job (PF-07).
- **Measure without ears and without naming songs:** over the real set's tracks that have
  vocals and a title of ordinary words, the share whose transcript contains the title's words
  (the "title-hit rate"); time and memory per song; and the share of transcribed lines that
  recur at least twice in their song (singers repeat; hallucinations mostly do not).

**Go ahead only if** the title-hit rate is at least 50 %, a song takes at most 30 s and 1 GB
on the dev Mac, and the licences are clean. Otherwise record the numbers under "Not met" and
stop here; TX-11 then links by titles and tags alone.

**Build, if it goes ahead.**
- Store per track: lines with start and end times and a confidence; a line is *believed* only
  if it recurs at least twice or contains a title word. The famous line is the believed line
  that contains the title's words, else the most repeated one.
- **Sung words stay local** (ADR 0042). Transcripts are stored in the library only; they are
  never exported, never written to a report that leaves `target/`, and the API and the
  console may show at most the linking words of a transition (five words at most), never a
  line. Lyrics are licensed separately from recordings; counsel reviews this (RL-09).
- Manifest entry with licence and training-data note (the model was trained on audio
  collected from the internet; that note goes to counsel with the others).

**Done when.** The spike's numbers are recorded, and either the store and its tests exist or
the ticket is closed as "not built" with the reason.

## B. Stems

#### ST-01 · The wall between the two builds (ADR 0024) · M

**Do.**
- **ADR 0024** (cited by the docs since M8 and never written): separators are a boundary with
  several implementations, each with an id, the stems it really isolates, a grade
  (`analysis` or `playback`) and whether it may ship. Research-only weights may be used on
  the owner's Mac and may never be distributed. It names the routes for a sellable build
  (`plan.md` section 5) and amends ADR 0002, 0003, 0005 and 0017.
- **Compile-time wall.** A cargo feature `research-models`, off by default, on `dj-analysis`
  and passed through by `dj-cli`. Research-only manifest entries live in a second file,
  `models/MANIFEST.research.toml`, compiled in only with the feature
  (`crates/dj-analysis/src/models.rs` embeds the manifest with `include_str!`). The existing
  test that rejects off-list licences keeps guarding the main manifest untouched.
- **Run-time switch as well.** `analysis.stems.allow_research_models`, off by default. Both
  are needed. Tests: without the feature the research entries do not exist in the binary;
  with the feature and the switch off they are refused.
- `scripts/fetch-models --set research` fetches them, from the source and at the hash the
  manifest pins, after printing the licence note. `scripts/console --research` builds with the
  feature and turns the switch on for that run.
- **Reword the rule.** `AGENTS.md` and ADR 0002 list "HTDemucs weights" as banned outright.
  Change both to: research-only weights (HTDemucs, SCNet and any other trained on restricted
  data) are banned from anything distributable and allowed only behind `research-models`
  (ADR 0024). The owner decided this (`plan.md` section 1).
- Extend `StemSeparator` (`crates/dj-analysis/src/traits.rs`) with what the ADR says each
  separator declares.

**Done when.** The tests above pass; `cargo build --workspace` and CI build without the
feature; the default binary contains no research manifest entry (a test greps the embedded
manifest); the docs agree.

#### ST-02 · The splitter on rten · L

**Do.**
- Bring the TR-06 spike back as production code (`docs/acceptance/m8.md`, "TR-06", records the
  export, its commit and its hash): the network runs on rten; the short-time transform, its
  inverse and the overlap-add between 7.8 s segments are ours, in Rust. If the signal code is
  ported from the export project's MIT host code, keep its notice (RL-03).
- **Check it against the reference.** Run the reference implementation once, outside the
  build (a Python environment under `target/`, never a dependency), on three fixtures;
  the residual between its stems and ours must be below −40 dB. If the reference cannot be
  installed, compare against the fixtures' exact stems instead and record that the reference
  check is still owed.
- **Bounded memory.** Segment by segment, streaming the input and the output: peak ≤ 1.5 GB
  at any track length.
- **Deterministic** for a given thread count; fix the thread count for separation and record
  the separator's version in the provenance.
- **Trial SCNet, time-boxed to one day.** Find or make an ONNX export (making one is Python
  outside the build), check every operator runs on rten, measure time, memory and the residual
  against the fixtures' exact stems. If it runs within twice `htdemucs`'s time and 1.5 GB, add
  it as a second research-only separator selectable by `analysis.stems.separator`. The default
  stays `htdemucs` until the owner has compared them by ear (listening checklist: drum punch,
  vocal bleed, cymbals). Make no claim about which sounds better.

**Done when.** `dj bench` gains a `separation` part and it passes: ≤ 60 s and ≤ 1.5 GB for a
4-minute song on the dev Mac. Residual against the reference below −40 dB (or the owed note).
Two runs give identical stems.

#### ST-03 · Stem storage: 100 MB a song, summing to the mix exactly · M

**Why.** Stored as today, stems are 339 to 369 MB a song. And a stem that is muted or boosted
must be able to hand back to the untouched file without a click.

**Do.**
- **Store three stems, derive the fourth.** Vocals, drums and bass are stored; `other` is
  computed when stems are loaded as the file minus those three. The four then sum to the file
  sample for sample, by construction, whatever the splitter did and however the three were
  stored (ADR 0017 already requires stems to sum to the track).
- **16-bit, losslessly compressed,** at the file's own sample rate. Use a pure-Rust FLAC
  encoder if one passes `cargo deny check` and round-trips exactly (symphonia already decodes
  FLAC); otherwise store raw 16-bit and record that the budget is 130 MB instead of 100.
- Keyed by content hash, separator id and separator version, as `FsStemStore` keys today.
  Stems made by a previous format are re-made, not migrated.
- **A cap.** `library.stems.cache_gb` (default 20). Over it, the stems of the tracks used
  longest ago are deleted; stems of tracks in the current plan are never deleted. The status
  reports the cache's size.

**Done when.** Round trip: the three stored stems come back within one 16-bit step, and the
four loaded stems sum to the decoded file with a residual below −90 dB, for every supported
file format. A 4-minute fixture's stems take ≤ 100 MB (or ≤ 130 MB with the note). The cap
evicts in the stated order in a test.

#### ST-04 · Separation in the background; stem levels into the analysis · L

**Do.**
- Separation is a job under the scheduler (PF-07), after beat analysis. Order: tracks in the
  current plan, then the shortlist, then the rest in path order. With nothing playing, it
  works through the library.
- A set never waits for it. When a track's stems are stored, a "library grew" event (PF-03)
  tells the session; the planner may use them from the next replan after that event.
  `has_stems` stops being hard-coded (`crates/dj-cli/src/library.rs:124`).
- **A stems layer in the analysis.** Right after separation, compute and store each stem's
  level per beat, keyed by separator id so the beat analysis cache is untouched. AN-03 and
  AN-05 add their products (activity, vocal lines, per-stem pitch-class profiles) to this
  layer when they land, computed from the stored stems without separating again.
- **Stem waveforms for the screen** (HU-22's engine half): the waveform store gains the four
  stem lanes; track detail says `stems: true`.
- The status reports stems ready, total and what is being separated.
- Resumable by segment; a crash mid-song loses that song's progress only.

**Done when.** With fixture stems injected in place of a separator: store, event, replan and
use, end to end in a test, with the log replaying to the same timeline. On the real set in the
personal build: separation completes for every track; the loaded stems sum to each file below
−90 dB; a set started before separation finishes plays without a fault and begins using stems
when they arrive (aggregate numbers only).

#### ST-05 · Playing stems inside the memory budget · L

**Do.**
- **Stems are loaded as windows.** `MediaCache` loads a track's stems only for the spans of
  the timeline where a stem lane differs from 1 or a clip names its stems (EN-02), plus a 2 s
  margin each side. Everywhere else the deck plays the mix buffer it already has. Because the
  stems sum to the file exactly (ST-03), switching between the mix and the stem sum at a
  window's edge is inaudible by construction; a test proves the output across an edge equals
  the mix-only render below −90 dB.
- The loader gives a "ready by" time for a window, as it does for tracks (TR-15). A
  transition whose stems cannot be ready is replanned in its stemless form.
- A byte budget for stem windows (PF-04: 500 MB). A mashup passage of 64 bars for two songs
  fits; when a plan would not, the planner is told and chooses a shorter or stemless form.
- The existing vocal handover runs on real stored stems.

**Done when.** `dj bench playback --check` passes the stems budget (≤ 1.2 GB steady, ≤ 1.5 GB
peak) through a set with stem techniques on fixture stems. The edge test passes. The
allocation and real-time tests cover the new path. Render speed stays above 20 times real
time.

#### ST-06 · The sellable build's ears, and a seat for a licensed splitter · M

**Do.**
- **Prove Apple's analysis first.** The macOS 27 SDK on the dev Mac contains
  `MusicUnderstanding.framework`. Read its interface from the SDK, then write the smallest
  Swift program that analyses one fixture and prints the instrument activity for vocals,
  drums, bass and other. Record what it returns, its time resolution, and how long it takes.
- **Bridge it.** A small Swift file compiled by the build script into a static library with a
  C interface, called from an `ffi` module (AGENTS.md's rule for `unsafe`). Behind a cargo
  feature, with a run-time check that the framework is present: CI's runner is macOS 26 and
  must still build and pass. It is the second activity source of AN-03, graded `analysis`.
- **Measure it** against the fixtures' exact vocal lines: frame-wise agreement, and line
  starts and ends within how many beats. Use it for S6, S11 and vocal-aware mix points only if
  agreement is at least 80 %; record the number either way. Synthetic vocals may not be what
  the framework was built for, so also report, on the real set in the personal build, its
  agreement with the activity from the vocal stem (aggregate only).
- Results are cached with the OS build in the provenance and are not recomputed when the OS
  changes, so a library's analysis stays stable.
- **The seat for a vendor's splitter.** Nothing vendor-specific is written. Document in
  `docs/release/stem-vendors.md` what a library must offer to drop in behind `StemSeparator`
  (four stems from a file, offline, on Apple Silicon, callable from C, redistributable), and
  what the owner should ask for (a written warranty and indemnity on the training data,
  activation that works offline, a price per seat, size and speed on an 8 GB Mac), with the
  four vendors found and Spleeter's open question.
- **Run the sellable build's set.** Audit the real set with default features: record the
  per-transition gates and V1 to V6. This is what a buyer would hear today.

**Done when.** The program's findings are recorded; the bridge builds and is skipped cleanly
where the framework is absent; the agreement numbers are written down; the vendor note
exists; the sellable build's aggregate is in `docs/acceptance/m10.md`.
