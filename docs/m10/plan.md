# M10: the show (master plan)

Status: proposed, 2026-12-03. Nothing here is built. Written for an agent to execute from start
to finish without the owner in the loop. Every decision the owner had to make is in section 1,
every other decision has a default the executor records in an ADR, and what only the owner can
do (accounts, a lawyer, listening, looking) is collected in section 8 instead of stopping work.

The goal, in the owner's words: transitions that are "mind blowing"; a console that is
"appealing and satisfying to look at"; performance that is good; and nothing in the way of
charging for the software one day.

The plan is six files. Read this one first, then the file of the track you are working on.

| File | Holds |
|---|---|
| `plan.md` | Decisions, where things stand, the bar, scorecard additions, the two builds, order of work, rules, owner-only work, risks, sources |
| `1-groundwork-performance.md` | GW and PF tickets: a green baseline, and budgets for an 8 GB Mac |
| `2-analysis-stems.md` | AN and ST tickets: what the software hears, and stems in two builds |
| `3-engine-transitions.md` | How the DJ decides (design), then EN and TX tickets |
| `4-show.md` | The visual specification, then SH tickets |
| `5-release.md` | RL and FIN tickets: the sellable build, and the hand-over |

It absorbs the open work of the earlier plans: TR-07, the stem half of TR-08, TR-11, TR-12,
TR-13, the rest of TR-14 and TR-19 (`docs/transitions/plan.md`); the engine half of HU-22
(`docs/host/plan.md`); and every open row of `docs/backlog.md` (section 6 says where each went).
A console plan written earlier the same day against a stale checkout
(`docs/ui/overhaul-plan.md`, never committed) is replaced by `4-show.md`.

## 1. Decisions the owner has made (2026-12-03)

| Question | Answer |
|---|---|
| What is wrong with the console | Its look, how little it shows and how little there is to do; "most importantly: it isn't appealing and satisfying to look at". The console meant is the M9 one (control screen and display) |
| What it should be | A live visual show: the music as a landscape. The waveform is a glowing ribbon you travel along, pulsing on the beat; the next song's ribbon merges in during a mix; position stays readable |
| Where it is watched | On the DJ Mac, by the owner. No TV, tablet or phone layout in this plan |
| The scientific detail | Show first, detail on demand. The landscape is the whole screen; the DJ's choices appear as short moments inside it; scores, curves and numbers are one click away |
| Which transitions should amaze | All four kinds: mashups (one song's vocal over another's beat), invisible blends, big moments (drops, builds, cuts), clever song choices |
| What is wrong with transitions today | "Boring or samey" and "rough or clumsy". These are attacked first |
| Stems and licences | Two builds. The personal build may use the best research-only splitter behind a switch. The sellable build uses only cleared components. Every technique has a form that needs no stems |
| Selling | A direct download from the owner's own website with a licence key. Packaging, signing and the licence check are prepared and switched off until wanted |
| Who it is for | Party hosts, working DJs, venues, and the owner |
| Smallest Mac | Apple Silicon with 8 GB |
| Where music comes from | Files only. The code stays neutral about the source, and a note records which services could be approached later |
| Repository licence and visibility | Decide later. The repository is public and has no licence file; the plan records the risk and prepares both paths (RL-09) |
| Test music | The owner's folder, read only. Its path is in `~/.config/dj/eval-music` on the owner's Mac (one line), used when `DJ_EVAL_MUSIC` is not set. It is never written in this repository |

Decisions from earlier plans that still hold: research-only stem weights are allowed for
personal use and never shipped (go-ahead 2026-12-02, `docs/acceptance/m8.md`); Skip is a request
(ADR 0026); the music is open format; measurements come first and the owner judges by ear and
eye at the end, with thumbs and reasons in the console (ADR 0027).

Decisions of 2026-12-02 that today's answers replace (`docs/host/plan.md`, ADR 0030): two
surfaces with the picture on a TV (now one screen on the Mac, the display window kept as a
clean feed of the same scene); "calm, then scientific" on the display (now show first, detail
in an inspector); "nothing pulses on the beat" (now a pulse at the now line, inside the limits
in `4-show.md`).

Consequences the executor must respect:

- **No stops.** Earlier plans had "stop and ask the owner" points. This one has none. Where a
  ticket cannot meet its "Done when", follow the rule in section 7 and carry on.
- **The owner's library is private and this repository is public.** Never commit audio, stems,
  transcripts, the music folder's path, or any file, album or artist name from it. Real-music
  results stay under `target/`; only aggregate numbers go in `docs/`.
- **The two builds must not leak into each other.** Research-only weights are compiled out of
  anything that can be distributed (ST-01), and a release cannot be built with them (RL-11).

## 2. Where things stand, measured

File references are to commit e866fb9. Numbers marked (planning) were measured on 2026-12-03
while this plan was researched; GW-04 measures them again and records the baseline.

### 2.1 Transitions

- Real music, latest recorded set: 86 of 94 transitions meet every gate (91 %; the M8 target
  of 95 % is unmet). Failing: hole 5, beat offset 2, jump 1. Prediction error p90 0.79 LU and
  0.64 dB. 107 tracks, 81 fit for beat-matching.
- **Samey.** Of those 94: echo-out 53, cut on the one 16, bass-swap blend 11, tempo-ramp blend
  6, filter fade 5, quick blend 3. Three of four transitions are an echo-out or a cut, each
  with the same fixed parameters. On the fixtures at three seeds (planning): echo-out 31, cut
  17, bass-swap blend 13, quick blend 5 of 66.

Why, with where it lives:

1. **Nothing rewards variety or impact.** A step costs the transition's cost plus tempo and
   energy terms (`SelectionConfig`, `crates/dj-core/src/config/planner.rs`). There is no term
   for what was played before, and the gates treat contrast as a fault unless the technique is
   a cut (`declares_drop` is true for `CutOnOne` only and `declares_build` is always false,
   `crates/dj-audit/src/run.rs:562-563`).
2. **A technique has no parameters.** `TransitionSpec` carries the template, the pivot, a
   length, a tempo plan and a pitch shift (`crates/dj-core/src/transition.rs:99-123`). Envelope
   shapes, echo timing and filter settings are global configuration, the same every time.
3. **Across a tempo or key gap there are two moves:** echo-out and cut. Blends need tempo
   within the ramp limit and compatible keys, and an unknown key is costed as a likely clash.
4. **The predictor sees level only.** It predicts S1 and S2 from loudness and gain; EQ and
   filters are left out (`crates/dj-planner/src/predict.rs:1-8`). Bass clash (S5) is neither
   predicted nor costed although the per-beat bass level is stored. S6 and S11 are never
   computed (no vocal data).
5. **The planner reads little of what the analysis knows.** From the mix map it uses the body
   level, per-beat loudness, and each point's bar, time, before and after levels and fade-out
   flag. Drums before and after, pitched content, low-band level, intro kind and ending kind
   are stored and unread.
6. **The analysis has no musical events.** No hooks, drops, builds, breakdowns or vocal lines;
   `vocal_activity` is always empty; section roles are "high" or "low" against the median. The
   bar-to-bar similarity used to find sections is computed and thrown away.
7. **The engine's vocabulary is small.** A clip cannot loop or jump (warp anchors must strictly
   increase, `crates/dj-core/src/timeline.rs:679`). No reverb, no brake. The planner never
   writes the mid or high EQ, the filter resonance, the drums, bass and other stem lanes, or
   the master gain, all of which the engine has.
8. **No stems in production.** `has_stems` is hard-coded false
   (`crates/dj-cli/src/library.rs:124`); no separator is wired. The TR-06 spike showed
   `htdemucs` runs on the project's runtime (35 s a song, 0.92 GB); its code was not kept.
9. **A transition is two clips of two songs.** A song cannot appear twice in a set
   (`crates/dj-server/src/session.rs:1458`), entries come from the first 40 % of a song and
   exits from the second half (`entry_until_fraction`, `exit_from_fraction`), and the longest
   overlap is 64 beats. So no tease, no mashup passage, no entry on a late hook.
10. **Keys are weak.** Key detection is exact on about 30 % of tracks, and the planner shifts
    pitch by at most one semitone.
11. **Selection is thin.** A fixed energy arc, tempo, key and artist separation. The style
    value was never built (`style: None`, `crates/dj-server/src/session.rs:1192`).
12. **Two limits disagree.** The planner allows tempo ramps up to 10 %
    (`sync_with_ramp_max: 0.10`); the scorecard's stretch gate (S12) is 8 %.

### 2.2 The console

The M9 console works and is flat: grey cards on the control screen; on the display three flat
lanes on black with monospace labels; the reveal leaves about half the screen empty; Library
and Health are plain tables. It does have the data a better picture needs: waveforms in three
lanes at 188 points a second, beats, bars and sections, artwork, the decision trace and
shortlist, each transition's warp, lanes and prediction, the time that is heard, an output
meter, steering commands and ratings. One defect: in a development build the screens stay
blank ("Failed to execute 'postMessage' on 'BroadcastChannel': Channel is closed", from
`ui/src/host/channel.ts` used in `ui/src/display/Display.tsx`, under React's `StrictMode`).

### 2.3 Performance (planning; dev Mac: M5 Pro, 18 cores, 64 GB; files in `target/perf-audit/`)

| Area | Measured | Why |
|---|---|---|
| Playing, no stems | 542 MB with 3 tracks loaded, 632 MB with 4, peak 878 MB | A track is held whole as 32-bit float stereo at 48 kHz, 92 MB per 4 minutes (`crates/dj-engine/src/media.rs`). Loading one makes 349 MB of copies; the live measurer deep-copies both songs |
| Playing with stems, as designed | about 1.65 GB steady, near 3 GB at peak (estimate) | Four more full-length buffers per track |
| Analysis | 1.1 to 1.4 GB per worker for a 4-minute track, 2.1 GB for 10 minutes; 4 workers 4.6 GB | The file and the model's work are held whole |
| Analysis threads | The cap does nothing | The supervisor sets `RAYON_NUM_THREADS` (`crates/dj-cli/src/analyze.rs:181`); the runtime reads a different variable, so each worker uses every performance core |
| Cold start | 142 s to first audio for 12 tracks; about 21 minutes for 107 | The set starts only when the whole folder is analysed (ADR 0021), and workers run at background priority even when nothing plays |
| Large libraries | 3.3 s and 0.8 GB at 5,000 tracks, 12.3 s and 3.1 GB at 20,000, twice per start | Every analysis is read and parsed; one loop is quadratic (`crates/dj-cli/src/play.rs:607-611`) |
| Render thread | Worst block 718 µs of a 2,667 µs budget (27 %), no underruns | It is an ordinary thread: no real-time scheduling, no workgroup |
| Stems on disk | 339 to 369 MB a song as stored today (`FsStemStore`, raw float) | 36 GB for 107 songs |
| Planner | 9.5 ms per choice at 107 tracks, 44 ms at 20,000 | Fine |
| Display | Draw p95 0.6 ms at 1080p (M9 record) | Fine; the new scene must be measured again |
| Soak on 4-minute tracks | Failed its own verdict: 53 plan errors, 12.3 s quiet | Unexplained (GW-05). The fixture soak passes |

### 2.4 Release and law (planning; not legal advice)

- `cargo deny` and the npm licence check pass: no GPL, LGPL or AGPL. MPL-2.0 in the 15
  symphonia crates needs a statement and a source pointer. Vendored C++ (Signalsmith Stretch,
  SQLite, BLAKE3) needs its notices added by hand.
- **Blocks selling:** an AAC decoder is bundled (symphonia's `aac` feature, `Cargo.toml:36`),
  which Via LA licenses per product; the Beat This! model's training-data note has not had a
  lawyer's eye; the product name is not cleared.
- **Before a first release:** notices; an EULA and a privacy statement; models fetched from
  somewhere the owner controls (today a third party's repository and a mutable release asset);
  an app bundle, signing, notarization and an updater (none exist); the UI embedded; the word
  "Camelot" out of the API and screens (reported as another company's mark); a compile-time
  wall around research-only models (ADR 0024 is cited by the docs and was never written, nor
  was ADR 0025).
- **Stems for sale:** no open four-stem weights have a clean chain. The dataset nearly all of
  them train on forbids commercial use, and its maintainer says that covers running a
  pretrained model. The routes are a licensed on-device library, Apple's Music Understanding
  framework for analysis only (present in the macOS 27 SDK on the dev Mac), or Spleeter once a
  person has cleared its weights. Patents on stem-based DJ mixing are reported
  (Algoriddim); a lawyer checks them before stems ship in a product.
- The app makes no outbound connection, has no telemetry, and listens on 127.0.0.1 without
  authentication.

## 3. The bar

No shipping product found does these automatically: a vocal over another song's beat mid-set,
a hook teased before its song arrives, a drop swap or double drop, a link by a word or a
sample, or a technique chosen to differ from the last few. The strongest research system
still trails a human DJ by about one point in ten on pop. Doing those moves reliably is the
bar. Five findings shape the design (sources in section 11):

1. **Vocals decide quality.** Placing mix points around vocal lines and never letting two
   vocals overlap moved listener scores more than any effect did.
2. **Check before playing.** The best recent system renders each candidate transition,
   checks it for faults and repairs it. This engine renders 20 to 55 times faster than real
   time, so it can audition a handful of candidates before each transition (TX-04).
3. **Variety has to be scored.** Listeners notice a repeated technique. The planner gets a
   memory of what it just did and a budget for big moments (TX-03).
4. **Matching sidesteps weak key labels.** Comparing a vocal's notes with the other song's
   bass and harmony across shifts of up to two semitones finds what fits without trusting a
   key name (TX-07).
5. **Pace.** Open-format sets move in waves of three to five songs, and a song often leaves
   after its second hook (TX-05, TX-10).

The owner cannot be asked to listen until the end, and the executor cannot hear at all. So
"mind blowing" is built as things that can be counted (section 4), then judged by the owner
from a listening pack and ratings (TX-13). Never write that something sounds or looks good.

## 4. Scorecard additions

S1 to S15 (ADR 0022) stay. GW-03 adds the following to the audit, and ADR 0022 is amended.

**Per transition**

| # | Metric | Definition | Gate |
|---|---|---|---|
| S6 | Vocal clash | As defined in ADR 0022; computed whenever both songs have vocal activity from any source (AN-03). Today it is never computed | ≤ half a bar |
| S11 | Vocal cut | As defined; computed when the outgoing song has vocal lines | as defined |
| S16 | Impact | Only where the technique declares a moment (a drop, a cut, a reset): the incoming song lands on its downbeat within 25 ms, its level over the first bar is at least its body level minus 2 LU, and its low band is back within one beat | always, when declared |
| S17 | Seams | At every loop seam and every jump inside a clip: energy in the 5 ms around the seam is at most 6 dB above the 50 ms before it | always |

A technique that declares a build is exempt from S4 as today; one that declares a moment gets
S2's 8 dB allowance as a cut does. TX-02 makes both declarations part of every technique.

**Per set** (a set of at least 12 transitions; reported for every audit, gated on the fixture
sets in CI and on the real set at each style value)

| # | Metric | Definition | Gate |
|---|---|---|---|
| V1 | Spread | Share of the most used technique family | ≤ 40 % (56 % today) |
| V2 | Runs | The same family three times in a row; the same variant (family, length and parameters) twice in a row | never |
| V3 | Range | Distinct families in 20 transitions | ≥ 5 without stems, ≥ 7 with |
| V4 | Moments | Share of transitions that declare a moment | style 0: ≤ 1 in 8; style 0.5: 1 in 6 to 1 in 3; style 1: 1 in 4 to 1 in 2 |
| V5 | Song length | Median share of a song that is played | falls as style rises (TX-10 sets the bands) |
| V6 | Level steps | Difference in body level after normalisation between neighbours | ≤ 3 LU |
| V7 | Stems used | With stems ready, share of transitions using a stem technique | ≥ 40 % at style ≥ 0.5 |
| V8 | Wow inventory | Counts per set of: mashup passage, tease and recall, drop swap, double drop, roll or freeze into a drop, link by word, key lift | reported, with every one passing its own gates; at style ≥ 0.5 with stems, at least one mashup passage per 10 transitions when the mashup map has an eligible pair |

Real-music target: at least 95 % of transitions meet every per-transition gate, at each of
three style values, over seeds 1 to 5, with every exception looked at and written down. A
threshold may be changed only with a recorded reason; loosening one to make a failure pass is
not a reason.

## 5. The two builds

| | Personal build | Sellable build |
|---|---|---|
| How it is made | `--features research-models`, and the setting `analysis.stems.allow_research_models = true` | Default features. The release script refuses anything else |
| Splitter | `htdemucs` on rten (research-only weights), others on trial | None that plays audio, until the owner signs with a vendor or clears open weights. A seat for one is built (ST-06) |
| Vocal awareness | From the vocal stem | From Apple's Music Understanding activity analysis on macOS 27 and later; otherwise none |
| Stem techniques, mashups, teases without the vocal | Yes | Fall back to their stemless forms |
| AAC | Either decoder | The system's decoder only; no AAC decoder in the binary (RL-01) |
| Distribution | Never. Not signed for distribution, not uploaded | Signed and notarized when the owner has an account |

A set must never depend on stems being ready, in either build.

## 6. Order of work

Sizes: S is one small change, M one ordinary change, L several changes with real unknowns.

**One agent working alone follows this order.** Each step ends with `main` green.

1. **A baseline you can trust:** GW-01, GW-02, GW-03, GW-04, GW-05, PF-01.
2. **The first audible win** (less rough, less samey, no stems needed): AN-01, TX-01, TX-02,
   TX-03, EN-04, PF-04, TX-04.
3. **The first visible win** (the landscape, on data that exists today): SH-01, SH-02, SH-03,
   SH-04, SH-05, SH-06.
4. **Room on an 8 GB Mac:** PF-02, PF-07, PF-03, PF-05, PF-06, GW-06.
5. **Stems, and hearing more:** ST-01, ST-03, ST-02, ST-04, ST-05, AN-03, AN-02, AN-04, AN-05,
   AN-06.
6. **New vocabulary:** EN-01, EN-02, EN-03.
7. **The transitions the owner asked for:** TX-05, TX-06, TX-07, TX-08, TX-09, TX-10, AN-07,
   TX-11, TX-12.
8. **The show, finished:** SH-10, SH-07, SH-08, SH-09, SH-11.
9. **A build that could be sold:** ST-06, RL-01 to RL-11.
10. **Proof:** TX-13, FIN-01.

**Several agents** can run three lanes at once: sound (steps 1, 2, 5, 6, 7), show (steps 3
and 8), machine and product (steps 4 and 9). Files many tickets touch, so never two at once:
`crates/dj-planner/src/templates.rs`, `compile.rs`, `sequence.rs`, `predict.rs`;
`crates/dj-server/src/session.rs`; `crates/dj-core/src/analysis.rs`, `timeline.rs`,
`transition.rs` and `config/`; `crates/dj-cli/src/play.rs` and `library.rs`; `schemas/` and
`ui/src/api/types.gen.ts` (regenerate, never merge).

| Ticket | What | Needs | Size |
|---|---|---|---|
| GW-01 | Record the decisions; retire what they replace | nothing | S |
| GW-02 | CI green again | nothing | M |
| GW-03 | Scorecard additions in the audit | GW-02 | M |
| GW-04 | One evaluation protocol, and today's baseline | GW-03 | M |
| GW-05 | The soak that failed on four-minute tracks | GW-02 | M |
| GW-06 | Hardening from the backlog | GW-02 | M |
| PF-01 | `dj bench` and the budgets | GW-02 | M |
| PF-02 | Analysis inside a memory budget | PF-01 | L |
| PF-03 | Start on the first songs; take in the rest as it arrives | PF-02 | L |
| PF-04 | Playback memory, and decoding a window | PF-01 | M |
| PF-05 | Real-time scheduling for the render thread | PF-01 | M |
| PF-06 | Large libraries | PF-01 | M |
| PF-07 | One heavy job at a time | PF-02 | M |
| AN-01 | Band levels per beat, stored repetition, a fuller mix map | GW-04 | M |
| AN-02 | Builds, drops, breakdowns; section roles against truth | AN-01 | L |
| AN-03 | Vocal activity and vocal lines, from whichever source the build has | ST-04 | L |
| AN-04 | Hooks | AN-01, AN-03 | M |
| AN-05 | A key that can be trusted, and notes per beat | AN-01, better after ST-04 | L |
| AN-06 | Tags, title words and a sound character | nothing | M |
| AN-07 | Sung words: a spike, then built only if it measures up | ST-04, AN-03 | L |
| ST-01 | The wall between the two builds (ADR 0024) | nothing | M |
| ST-02 | The splitter on rten | ST-01 | L |
| ST-03 | Stem storage: 100 MB a song, summing to the mix exactly | ST-01 | M |
| ST-04 | Separation in the background; stem levels into the analysis | ST-02, ST-03, PF-07 | L |
| ST-05 | Playing stems inside the memory budget | ST-03, PF-04 | L |
| ST-06 | The sellable build's ears, and a seat for a licensed splitter | ST-01, AN-03 | M |
| EN-01 | Loops and jumps inside a clip (ADR 0025) | GW-03 | L |
| EN-02 | Stem-source clips; a song on two decks; a song twice in a set | EN-01, ST-05 | L |
| EN-03 | Effects: reverb, echo hold, brake and spin-back, riser | EN-01 | L |
| EN-04 | The lanes nobody writes; headroom for four decks | nothing | M |
| TX-01 | The remaining rough edges | GW-04, AN-01 | L |
| TX-02 | Techniques with parameters | TX-01 | L |
| TX-03 | Variety and pacing | TX-02 | M |
| TX-04 | Audition: render, check, repair | TX-02, PF-04 | L |
| TX-05 | Leave and enter like a DJ | AN-02, AN-03, AN-04, TX-04 | L |
| TX-06 | Techniques that use the stems | ST-05, AN-03, TX-04, EN-04 | L |
| TX-07 | Mashups: the map and the passage | AN-05, EN-02, TX-06 | L |
| TX-08 | Tease and recall; loop-in | EN-02, AN-04, TX-04 | L |
| TX-09 | Big moments | EN-01, EN-03, AN-02, TX-03 | L |
| TX-10 | Choosing the next song; the style value | TX-05, better after TX-07 to TX-09 | L |
| TX-11 | Clever links | AN-06, TX-10; AN-07 if it was built | M |
| TX-12 | Skip, finished | TX-04 | M |
| TX-13 | Review until nothing new is found; the listening pack | every TX | L |
| SH-01 | Decisions, ADR 0031, and the development-build fault | nothing | S |
| SH-02 | The scene as data | SH-01 | M |
| SH-03 | Drawing it: WebGL2, glow, a fallback, a governor | SH-02 | L |
| SH-04 | The show: one song | SH-03 | L |
| SH-05 | The show: the mix | SH-04 | L |
| SH-06 | Controls over the show | SH-04 | M |
| SH-07 | The inspector | SH-05, SH-06 | L |
| SH-08 | Library, set log, health and ratings in the same language | SH-06 | M |
| SH-09 | The set as a journey | SH-04 | M |
| SH-10 | What the show needs from the engine as M10 lands | the AN, ST, EN, TX tickets it names | M |
| SH-11 | Proof: frames, budgets, audio, accessibility | every SH | M |
| RL-01 | AAC through the system; DRM files refused | nothing | L |
| RL-02 | Where each model comes from, and a mirror the owner controls | nothing | M |
| RL-03 | Third-party notices and a licences screen | nothing | M |
| RL-04 | Neutral vocabulary: key notation, and one place for the product name | nothing | M |
| RL-05 | A token on the local API | nothing | M |
| RL-06 | The app: a bundle with the engine inside | RL-05 | L |
| RL-07 | Signing, notarization, disk image, updates: scripted, waiting for the account | RL-06 | M |
| RL-08 | The licence file, built and switched off | nothing | M |
| RL-09 | Documents for counsel | nothing | M |
| RL-10 | The door for other sources; the website kit | nothing | S |
| RL-11 | The sellable build proves itself | RL-01 to RL-08, ST-06 | M |
| FIN-01 | Acceptance, hand-over | everything | M |

**The first audible win is step 2**, and it needs no stems: after it the set stops being three
echo-outs in four and every transition has been heard by the software before it plays.

**Where each backlog row went**

| Backlog row | Ticket |
|---|---|
| AudioToolbox decoder for AAC, HE-AAC, ALAC | RL-01 |
| Third-party notices | RL-03 |
| Legal review of the Beat This! data note | Section 8; RL-02 prepares the record and the fallback |
| Key model follow-ups 1 and 2 | AN-05 (2 as a time-boxed check); 1 stays unscheduled |
| Annotated set of real tracks | Section 8 (needs a person); AN-05 uses key tags where files carry them |
| CI red on `mix_map` | GW-02 |
| DSP fallback on swung material | RL-02 (the fallback if the beat model cannot ship) |
| Analyze lock; idempotency across restarts | GW-06 |
| Section roles untested | AN-02 |
| Loudness after normalization in selection | TX-01 |
| EQ kills and filter sweeps in prediction | AN-01, TX-01 |
| Watch the library during play | PF-03 |
| API authentication and rate limits | RL-05 |
| `CpalOutput` device loss on real hardware | GW-06 (simulated); section 8 (the real test) |
| Commercially cleared stems; wire a separator | ST-01 to ST-06 |
| Upstream a `reserve` for Signalsmith Stretch | Section 8 (it is a message to another project) |
| Guest rating page; automatic tuning from ratings | Not in this plan (section 10) |

## 7. Rules for the executor

Read `AGENTS.md` first; its rules hold. Section 7 of `docs/transitions/plan.md` and section 6
of `docs/host/plan.md` hold too, except where they say to stop and ask. In addition:

**Working alone**

- **Start from what is on `origin/main`.** Fetch first: other agents push from their own
  worktrees, and a checkout can be days behind. Read `git log` and
  `docs/acceptance/m10.md` to see which tickets are already done.
- **When a "Done when" cannot be met:** work the problem for as long as the ticket's size
  suggests (S half a day, M a day, L three days). Then write, in `docs/acceptance/m10.md`
  under "Not met", what was tried, the numbers, and the cause as far as it is known; take the
  fallback the ticket names (or the stemless, effect-less or prediction-only path if it names
  none); and go on to the next ticket. Never loosen a gate, delete a test, change a fixture or
  weaken a licence check to get past it.
- **A decision the plan does not cover** is yours: choose what protects uninterrupted audio
  first, then determinism, then simplicity, and record it in an ADR.
- **Research in this plan can be wrong.** It was gathered on 2026-12-03 from the web by
  research agents; items they could not confirm are marked. Before fetching any model or
  adding any dependency, read its licence text at the source, and run `cargo deny check` or
  `npm run licenses`. Before building on an API you have not used (Apple's Music
  Understanding, audio workgroups, the notary tool), prove it with the smallest program that
  could fail.
- **Never, whatever a ticket seems to need:** write to `~/Library/Application Support/dj`;
  change or move anything in the music folder; create an account, pay for anything, or accept
  terms on the owner's behalf; send a message, open an issue or a pull request on anyone
  else's project (Spleeter's maintainers say outright that licensing questions must come from
  a person); upload weights, builds or music anywhere; publish a release; submit anything to
  Apple; change the repository's visibility or add a licence to it; rewrite history or
  force-push; generate signing or licence keys that are meant to be real.

**Measuring**

- **You cannot hear and you cannot see.** Report numbers. Look at every screenshot and report
  page you produce, and describe faults as facts. What needs ears goes on
  `docs/listening-checklist.md`, what needs eyes on `docs/ui/visual-checklist.md`, each under
  an M10 heading.
- **Real music** is read from `DJ_EVAL_MUSIC`, or from the path in `~/.config/dj/eval-music`
  when the variable is unset (GW-04). Derived files stay under `target/`.
- **The feedback benchmark.** A change to `dj-planner` is committed with the benchmark's
  aggregate before and after when a feedback log is available: `DJ_FEEDBACK_HOME`, or the path
  in `~/.config/dj/feedback-home` if the owner has made that file. Bump
  `dj_planner::PLANNER_VERSION` when what is played changes.
- **Every TX ticket** reports, in `docs/acceptance/m10.md`: the fixture gates, the real-set
  aggregate (per-transition gates and V1 to V8) before and after, and S15.
- **Every ticket that adds work to the live process or the browser** runs `dj bench` (PF-01)
  and `e2e/audio.spec.ts` and records the numbers.

**Changing shapes**

- Analysis output changes shape several times: bump the analyzer version each time.
- Wire types change in most tickets: regenerate `schemas/`, `ui/src/api/types.gen.ts` and the
  UI fixtures in the same commit. Golden files change only deliberately; say why in the commit.
- Records written by earlier builds (`transitions.jsonl`) must still load and replay: the
  benchmark depends on it.
- **Running `dj`:** `DJ_HOME` under `target/`; `--models models`. The personal build is
  `scripts/console --research` (ST-01).
- **Node:** `ui/.nvmrc` says 26; the dev Mac's default `node` is 25.9. Use 26.
- **ADRs.** Write the two that were reserved and never written, then continue from 0031.
  Suggested: 0024 stem separators, research-only models and the two builds (amends 0002,
  0003, 0005, 0017); 0025 loops and jumps, stem-source clips, varispeed and effects (amends
  0010, 0013, 0015); 0031 the show (amends 0018, 0030); 0032 musical events in the analysis
  (amends 0008, 0023); 0033 techniques with parameters, variety and pacing (amends 0014);
  0034 audition (amends 0014, 0022); 0035 the mashup map; 0036 selection, links and style
  (amends 0014); 0037 memory and background work on an 8 GB Mac (amends 0011, 0015, 0021);
  0038 real-time scheduling (amends 0015); 0039 decoders in the sellable build (amends 0009);
  0040 the app bundle, updates and the licence file; 0041 key notation and product vocabulary;
  0042 sung words stay local.
- **Record as you go** in `docs/acceptance/m10.md`: what each ticket measured.

## 8. What only the owner can do

None of this blocks a ticket. FIN-01 hands the list over, with what was prepared for each.

| What | Why it needs the owner | Prepared by |
|---|---|---|
| Listen, and rate transitions in the console | Only ears can judge; ratings drive the report and the benchmark | TX-13 (listening pack), `docs/listening-checklist.md` |
| Look at the show | Only eyes can judge | SH-11, `docs/ui/visual-checklist.md` |
| Confirm `~/.config/dj/eval-music` names the right folder | The planner took the path from an earlier evaluation; the owner did not type it | GW-04 |
| Optionally create `~/.config/dj/feedback-home` naming the state directory that holds the ratings | So the benchmark counts real ratings | GW-04 |
| Join the Apple Developer Program; make a Developer ID certificate; store a notary profile | Signing and notarization need the account holder | RL-07 (the script takes the identity and profile names) |
| A lawyer's answers: the Beat This! training-data note; patents on stem-based mixing before stems ship; AAC through the system decoder; the EULA, privacy statement and terms of sale; stem export, recording and sharing of mixes, and sung words; ownership where commits carry an AI co-author line; the repository's licence and visibility; 8A-style key codes; the export classification; exposure from the training data of any shipped model | Legal judgement | RL-09 (drafts and a question list), RL-02 (provenance records) |
| Clear the product name | Trademark search and choice | RL-04 (one place to change it) |
| Talk to a stem vendor (AudioShake, zplane, LALAL.AI, Music.AI), or clear Spleeter's weights with Deezer | Contracts and prices; Spleeter's maintainers accept the question from a person only | ST-06 (`docs/release/stem-vendors.md`: what to ask for) |
| Choose a payment provider; generate the licence signing keys offline; set the refund policy | Money and secrets | RL-08, RL-10 |
| Host the website, the model mirror and the update feed | Accounts | RL-02, RL-07, RL-10 |
| Add a licence to the repository or change its visibility | Decided later | RL-09 |
| Run `dj bench` on a real 8 GB Mac; unplug a sound card mid-set | Hardware the executor does not have | PF-01, GW-06 |
| Send the Signalsmith `reserve` patch upstream | A message to another project | backlog |

## 9. Risks

| Risk | Handling |
|---|---|
| The metrics pass and the owner is still unimpressed | The wow inventory (V8) and variety gates make the set different by construction; the listening pack and ratings find the rest; a thumbs-down with a reason reopens the ticket it points at |
| Big moments sound cheap | A budget by style (V4), preconditions per technique, and audition (TX-04) before anything plays. Effects that only ears can judge are on the listening checklist and start modest |
| Audition makes planning slow or non-deterministic | It runs on stored audio through the deterministic offline engine, off the control loop, with a time budget and a fall back to prediction; a test renders the same candidate twice and compares bits |
| Stems artefacts are audible | Stems are used only where a lane differs from unity; the stored stems sum to the file exactly, so everything else is the untouched mix; per-technique items on the listening checklist |
| Memory on 8 GB | Budgets in PF-01 enforced by `dj bench`; stems loaded as windows; one heavy job at a time; pause on memory pressure |
| No 8 GB Mac to test on | RSS budgets are absolute; block times are held to half the allowance on the dev Mac; the owner runs the bench on real hardware later |
| A research finding is wrong (an API, a licence, a ruling) | Verify at the source before use (section 7); every model and vendor component sits behind a trait |
| The sellable build has no splitter | It still gets vocal-aware mix points (ST-06), variety, audition and the stemless moments; mashups arrive when the owner signs with a vendor |
| The landscape is slow or ugly on some GPU | A pure scene description drawn by two renderers; a governor that steps quality down; frozen frames the executor inspects; the owner's eye at the end |
| Sixty-six tickets | The order in section 6 lands value early (steps 2 and 3) and every later ticket stands on gates that already pass |

## 10. Not in this plan

- Streaming services (RL-10 only keeps the door open and writes the note).
- Layouts for a TV, tablet or phone; a guest page.
- Learning weights automatically from ratings (the report and benchmark stay the tools).
- Tone play, scratching, and anything that needs melody transcription.
- A learned audio-similarity model. AN-06 builds a sound character from features the analysis
  already has; OpenL3 (weights CC BY 4.0) is the candidate if that proves too coarse.
- Training a splitter. `2-analysis-stems.md` records what it would take.
- Exporting stems, recording a set to a file from the app, and showing lyrics (each raises a
  rights question; RL-09 lists them for counsel).
- The Mac App Store, Windows, Linux, DJ controllers.

## 11. Sources

Gathered 2026-12-03. Items the research could not confirm at a primary source are marked
(unverified); verify before relying on them.

**Technique and automatic mixing.** DJustify (propose, render, check, repair; vocal-aware
cues scored 5.6 against 4.8 of 10, a human 6.7), arXiv 2610.33434. Mosaikbox, ISMIR 2024
(stem rules raised ratings from 3.08 to 3.46 of 5; 16-bar transitions, ±8 % stretch, 55 s
minimum play, no vocal overlap over 2 s, transition points only at segment boundaries).
AutoMashUpper (beat-synchronous chroma compared across semitone rotations and beat offsets).
Kim et al. 2020, a study of real DJ mixes (transition lengths peak at multiples of 32 beats;
86.1 % of tempo changes under 5 %; 2.5 % of tracks transposed). AutoMashup 2025
(compatibility is not symmetric). Products compared: djay Automix, Apple Music AutoMix,
Spotify Mix, DJ.Studio 5, VirtualDJ 2026, Mixxx, Mixed In Key 11, Rave DJ. The technique
sources of `docs/transitions/plan.md` section 11 still apply.

**Stems.**
- MUSDB terms cover commercial inference: https://github.com/sigsep/sigsep-mus-db/issues/87
- Demucs weights "only for scientific purposes": https://github.com/facebookresearch/demucs/issues/327
- Separator comparison including drum attacks: https://arxiv.org/abs/2609.04224
- SCNet: https://arxiv.org/abs/2401.13276 ; weights statement https://github.com/starrytong/SCNet/issues/35
- Model table: https://github.com/ZFTurbo/Music-Source-Separation-Training/blob/main/docs/pretrained_models.md
- Spleeter: https://joss.theoj.org/papers/10.21105/joss.02154.pdf ; https://github.com/deezer/spleeter ; https://github.com/deezer/spleeter/issues/898
- Apple Music Understanding: https://developer.apple.com/documentation/musicunderstanding
- Vendor libraries: https://developer.audioshake.ai/sdk/overview ; https://licensing.zplane.de/technology/stems ; https://www.lalal.ai/local-processing-sdk/ ; https://music.ai/embedded-ai/
- djay runs on AudioShake: https://algoriddim.com/press_releases/447-algoriddim-unveils-djay-pro-5-with-next-generation-neural-mix-crossfader-fusion-and-fluid-beatgrid-
- Clean training data: Slakh2100 https://zenodo.org/records/4599666 ; SPDMX https://arxiv.org/abs/2611.09140
- Runtimes: https://github.com/robertknight/rten

**Selling a Mac app.**
- Developer ID and notarization: https://developer.apple.com/developer-id/ ; https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution ; https://developer.apple.com/documentation/security/hardened-runtime
- Local network privacy: https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy
- Packaging and updates: https://github.com/crabnebula-dev/cargo-packager ; https://sparkle-project.org/documentation/
- Licence files: https://keygen.sh/docs/api/cryptography/
- Payment providers (fees from third parties, unverified): https://www.lemonsqueezy.com/blog/2026-update ; https://support.stripe.com/questions/managed-payments-pricing ; https://polar.sh/docs/features/benefits/license-keys
- AAC licensing: https://www.via-la.com/licensing-2/aac/aac-faq/
- Vendor liability (Cox v. Sony, 2026): https://www.hklaw.com/en/insights/publications/2026/04/what-the-scotus-ruling-in-cox-v-sony-means-for-tech-providers
- Other vendors' terms: https://dj.studio/eula.pdf ; https://www.virtualdj.com/EULA/ ; https://www.algoriddim.com/eula
- Lyrics: https://www.gema.de/en/w/landmark-ruling-gema-against-openai
- Training data and fair use (Thomson Reuters v. Ross, 2026): https://ipwatchdog.com/2026/09/30/third-circuit-affirms-revised-fair-use-ruling-against-ross-ai-legal-research-platform-in-sealed-opinion/
- Whisper: https://github.com/openai/whisper/blob/main/LICENSE ; https://github.com/openai/whisper/blob/main/model-card.md
- MPL-2.0: https://www.mozilla.org/en-US/MPL/2.0/FAQ/
- Export: https://www.bis.gov/learn-support/encryption-controls/cryptography-for-data-confidentiality
- Key notation marks ("Camelot" as a registered mark: aggregator only, unverified): https://serato.com/latest/blog/18396/learn-serato-key-detection-display

**In this repository.** `docs/acceptance/m8.md` and `m9.md` (what was measured);
`target/perf-audit/` on the dev Mac (the performance audit's raw files, not committed).
