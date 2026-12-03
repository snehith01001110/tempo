# Transitions and skip: plan (M8)

> **Continued in M10 (2026-12-03).** Done: TR-00 to TR-06, TR-08 without stems, TR-09,
> TR-10, TR-14 step 1 and TR-15 (results: `docs/acceptance/m8.md`); TR-16 to TR-18 were
> replaced by M9 (`docs/host/plan.md`). The open tickets continue in `docs/m10/` under the ids
> of `docs/m10/plan.md` section 6: TR-07 as ST-01 to ST-05, the stem half of TR-08 as AN-03,
> TR-11 as TX-06, TR-12 as EN-01 to EN-03, TR-13 as TX-10, the rest of TR-14 as TX-12, TR-19
> as TX-13. The text below is kept for the record.

Status: proposed, 2026-12-01. Nothing here is built. Written for another engineer or model to
execute, so it states current behaviour with file references, what to build, and how each
piece is proved.

The goal, in the owner's words: the software should act like a high-end, talented DJ. It
should have full access to the music (vocals apart from the beat), be able to intertwine
songs, and treat Skip as a request ("can we skip this one?") that the DJ answers by choosing
when to leave and what to play.

## 1. Decisions the owner has made

| Question | Answer |
|---|---|
| Separating vocals from beats | Both: our own signal-processing separation as the always-available base, plus the best trained model behind a boundary so it can be swapped or licensed before any sale. Personal use for now |
| Skip | A request. The DJ picks the moment, up to about 60 s away, and picks the next song |
| Music | Open format: pop, hip-hop, R&B, dance, older hits, across tempos |
| Intertwining | Vocals over another beat, teasing the next song, swapping parts gradually. The software decides what sounds best |
| Style | Later, a slider from "regular" to "funky". It also governs how much of each song plays |
| Judging | Automatic measurements first. The owner validates only when the executor believes the result is the best it can make it, with thumbs up or down per transition in the console and a quick multiple-choice reason |
| Test music | The owner's own music folder, read only. Its path is given to the tools as `DJ_EVAL_MUSIC`; it is not written in this repository |

Two consequences the executor must respect:

- **No interim sign-offs on sound.** The owner is asked for decisions (section 9), not for
  listening, until the final hand-over (TR-19).
- **The owner's library is private and this repository is public.** Never commit audio,
  stems, or any report that names the owner's files. Real-music results live under `target/`
  and only aggregate numbers go into `docs/`.

## 2. What is wrong today, measured

A 14-track pop and R&B album from the owner's library was rendered as an automatic mix twice
(`dj render --auto`), with and without the beat model, and each transition was measured on the
rendered audio (loudness in 400 ms windows every 100 ms).

| | Old analysis (no beat model) | With the beat model |
|---|---|---|
| Tracks the planner may beat-match | 2 of 14 | 7 of 14 |
| Techniques used over 13 transitions | 9 filter fades, 4 echo-outs | 4 bass-swap blends, 1 tempo-ramp blend, 6 filter fades, 2 echo-outs |
| Transitions with a loudness jump over 6 dB in half a second | 8 of 13 | 11 of 13 |
| Worst jump | 15.8 dB | 22.1 dB |
| Hole below the surrounding music, median (range) | 10 dB (1.5 to 25) | 14 dB (3.6 to 21) |
| Tracks with a detected key | 1 of 14 | 1 of 14 |

(The last transition of each mix, into a near-silent interlude track, is left out of the hole
figures.) What the listener hears is the set nearly stopping and the next song slamming in.
Better beat detection alone does not fix it: the beat-matched blends had the deepest holes,
11 to 21 dB.

### Causes, with where they live

1. **The planner mixes at the wrong moments.** Mix-out cues are scored for being late and
   low in energy, mix-in cues for being early and low in energy
   (`crates/dj-analysis/src/describe.rs:196-230`). That describes a club track's DJ intro and
   outro. On a pop song it describes the fade-out and the sparse intro, so two quiet edges
   overlap. In the six transitions examined, the outgoing song was left 10 to 25 s before its
   end and the incoming song entered at its very start. Nothing forbids an exit inside a
   fade-out or an entry in a near-silent intro.
2. **Loudness is not part of the decision.** It is never a cost term. One feasibility check
   exists, for one branch of one technique (`crates/dj-planner/src/templates.rs:507-509`).
   Echo-out and cut have no loudness logic at all.
3. **The tests could not see it.**
   - The M3 loudness test takes its acceptable range from the level at the transition's own
     start (`crates/dj-cli/tests/acceptance_m3.rs:109-148`), so starting inside a fade-out
     makes a hole "in range", and its 3 s windows hide half-second jumps.
   - The planner and session test rigs carry no loudness data (`short_term_lufs: Vec::new()`
     in both `tests/support/mod.rs`).
   - Every fixture is club-shaped: none has a fade-out ending, a near-silent intro, or vocals
     (`crates/dj-fixtures/src/catalog.rs`).
4. **Beat detection on real music.** The beat model was not installed, and the fallback left
   12 of 14 tracks unfit for beat-matching. With the model, 6 of 14 still fail the downbeat
   test (`meter_confidence < 0.5`), and two tempos are an octave out (244 for 122, 166 for 83).
5. **Key detection rejects real songs.** A key is refused when `tonalness < 0.07`
   (`crates/dj-analysis/src/key.rs:92`). The 14 real tracks score 0.014 to 0.066 (their
   harmonic ratio, 0.31 to 0.95, passes). An unknown key costs nothing in the planner, so
   harmonic mixing is effectively off.
6. **Skip is a short, blind move.**
   - The target is whatever was already planned next; it is not re-chosen
     (`crates/dj-server/src/session.rs:622-629`).
   - The exit is the first phrase start within 16 beats, ignoring the song's structure and
     its mix-out cues (`crates/dj-planner/src/templates.rs:116-143`).
   - Only the shortest "express" variants are used (8 beats, or a 3 s crossfade).
   - Known defects: a skip during an echo-out's tail skips the song that just arrived (its
     `outgoing_end_s` is 10 ms after the pivot); `skip_compress_min_beats` is dead;
     ADR 0015 says the whole transition lies inside the window but the code does not check
     the end.
7. **The envelopes are steep.** In a filter fade the incoming song reaches full level by the
   midpoint and the outgoing one only starts to fade there
   (`crates/dj-planner/src/compile.rs:575-614`).
8. **The vocabulary is small.**
   - A clip cannot loop or jump inside a track: warp anchors must strictly increase
     (`crates/dj-core/src/timeline.rs:674-692`). So no loop-out, no loop-in, no tease.
   - No reverb, no brake. The planner never writes the mid or high EQ, the filter resonance,
     or the drums, bass and other stem lanes.
   - Stems exist only as interfaces (ADR 0017): no separator, nothing stored or loaded,
     `has_stems` is hard-coded false (`crates/dj-cli/src/library.rs:126-127`), and vocal
     activity is always unknown.
9. **Every song plays to its last 40 %.** Exits are only considered in the final
   `mix_out_region_fraction` of a song. A DJ often leaves after the second hook.
10. **Selection is thin.** It scores tempo, key, a provisional energy number and artist
    separation. With keys unknown and no notion of vocals, it cannot plan a route.

Also found, unrelated to sound: a music file that disappears (the owner moved a folder while
a set played) makes `LiveSet::tick` return an error, which ends the engine.

## 3. How a DJ decides, and what the software must do

The redesign follows the order a DJ thinks in.

1. **Know each song.** Where the beat is and where the "one" is; the key; where the vocal
   sings and where it rests; where the hooks, drops and breakdowns are; whether the ending
   fades out; what the intro is made of.
2. **Choose where to leave and where to enter.** Leave at the end of a phrase, after a hook,
   when the vocal has just finished a line, while the song is still at full level. Enter
   where the next song gives something worth hearing: a beat to ride, the top of a verse, or
   straight onto its hook.
3. **Choose the technique that fits the pair.** Long blend when tempo, key and structure
   allow. Echo-out or a cut on the one when they do not. An acapella bridge, a part swap or a
   tease when stems make it possible and the style asks for it.
4. **Keep the room at one level.** Whatever the technique, the combined loudness holds
   steady, two basslines never play together, two vocals never sing over each other, and the
   beats and keys agree whenever both songs are audible.
5. **Answer a skip like a person.** "Give me a moment": find the next good exit, choose a
   song that works from there, say what is about to happen, then do a real transition.

Three design choices carry this.

**A. A mix map per track.** Analysis produces, for each song, a list of candidate exits and
entries at phrase boundaries, each described by what is sounding there (level, drums, bass,
vocal, harmony) and what comes next. The planner chooses among them. This replaces the
late-and-quiet cue scoring.

**B. The planner predicts what a transition will sound like before choosing it.** From the
per-beat levels of each stem and the automation a technique would write, it computes the
combined loudness, bass overlap, vocal overlap, and tonal overlap through the transition, and
costs them. The planner still never touches audio and stays deterministic (architecture
rule): it works on stored features. A separate audit renders real audio and checks that the
prediction was right.

**C. One definition of "good", used three times.** The same metric definitions drive the
planner's prediction, the audit of rendered audio, and the acceptance gates. When the owner's
thumbs disagree with the metrics, the metrics are what gets fixed.

## 4. The scorecard

Computed by the audit (TR-01) on rendered audio. For each transition the audit also renders
each song alone with the same automation, so it knows what each contributed. "Body level" of
a track is the 70th percentile of its short-term loudness after normalisation: what the song
sounds like when it is going.

| # | Metric | Definition | Gate |
|---|---|---|---|
| S1 | Hole | min(body A, body B) minus the lowest 1.5 s loudness inside the transition | ≤ 3 LU |
| S2 | Jump | Largest rise in 400 ms loudness across 0.5 s, from 1 s before to 2 s after | ≤ 4 dB; ≤ 8 dB where the technique declares a drop |
| S3 | Exit level | Body A minus A's level over the 8 s before the transition | ≤ 4 LU (not leaving from a fade-out or a quiet part) |
| S4 | Entry level | Body B minus B's level over the 8 s after the transition | ≤ 4 LU, unless the technique declares a build |
| S5 | Bass clash | Time both low bands (under 150 Hz) are within 6 dB of their own body level | ≤ 1 beat |
| S6 | Vocal clash | Time both vocals are active (needs stems) | ≤ half a bar |
| S7 | Beat offset | While both drum parts are audible in a synced technique: offset between their onsets | median ≤ 12 ms, worst bar ≤ 25 ms |
| S8 | Downbeat match | In a synced technique, B's "one" lands on A's "one" | always |
| S9 | Key clash | Time both tonal parts are audible while the keys clash on the Camelot wheel | ≤ 2 s |
| S10 | Phrase | Exit and entry both on phrase boundaries; pivot on a downbeat | always, except a declared "sooner" skip |
| S11 | Vocal cut | The outgoing vocal is not cut mid-line, unless it is echoed out | ≤ −20 dB relative vocal level in the beat before it is removed |
| S12 | Stretch | Tempo change applied to any audible vocal; pitch shift | ≤ 8 %; ≤ 2 semitones |
| S13 | Skip latency | Skip pressed to transition start; acknowledged start time against actual | ≤ 60 s; within 0.25 s |
| S14 | Engine | Underruns, stretcher resyncs, plan errors | 0 |
| S15 | Prediction | Planner's predicted S1 and S2 against the audit's | p90 error ≤ 1.5 LU / 1.5 dB |

Gates apply to every transition on the fixture suite (CI) and to at least 95 % of transitions
on the real-music set, with every exception looked at and written down. TR-03 may adjust a
threshold only with a recorded reason; loosening one to make a failure pass is not a reason.

The fixture suite must fail these gates today. That is the starting point.

## 5. Stems: what each layer is for

Research summary (sources in section 11):

- **Our own signal-processing separation** (harmonic-percussive separation, centre
  extraction) is good for analysis: a percussive envelope, whether drums are present, a rough
  vocal-presence estimate. It is not good enough to play back as an audible instrumental or
  acapella. It is ours, with no licence question.
- **A trained model** is required for anything the owner asked to hear: vocals over another
  beat, part swaps, teases without the vocal.
- **No high-quality open 4-stem model is commercially clean.** HTDemucs, the 4-stem
  RoFormer and SCNet checkpoints, and Open-Unmix all depend on MUSDB18-HQ, whose maintainer
  confirmed in October 2026 that its restrictions cover commercial inference with a
  pretrained model. The HTDemucs author states the weights' licence is unclear and not MIT.
- **Recommended now (personal use):** `htdemucs` (the single model, not the fine-tuned
  ensemble): the best balance of quality, size and speed, strongest on drums and bass.
  Research-only weights: it may never ship in a product.
- **Commercial fallbacks, for later:** Spleeter 4-stems (MIT statement covers the weights in
  its paper, trained on Deezer's own data; about 3 dB worse and band-limited), or a licensed
  SDK (zplane STEMS, AudioShake; both native libraries, terms by contract).

So the separator is a boundary with more than one implementation, and every stems-aware
technique has a stemless fallback. A set must never depend on stems being ready.

## 6. Order of work

```
A  Foundations     TR-00 fixes ─ TR-01 audit ─ TR-02 fixtures ─ TR-03 gates and baseline
B  Hear the music  TR-04 beats ─ TR-05 key      (parallel with)  TR-06 runtime spike ─ TR-07 stems
                   TR-08 mix map   (needs TR-04, TR-07)
C  Decide          TR-09 predictor ─ TR-10 mix points and loudness ─ TR-11 techniques
                   TR-12 engine vocabulary ─ TR-13 selection and style
D  Skip            TR-14 skip as a request ─ TR-15 loader
E  Console         TR-16 transition log and feedback API ─ TR-17 console ─ TR-18 feedback report
F  Proof           TR-19 review loop, gates, hand-over
```

Sizes: S is one small change, M one ordinary change, L several changes with real unknowns.

| Ticket | Needs | Size |
|---|---|---|
| TR-00 | nothing | S |
| TR-01 | TR-00 | L |
| TR-02 | nothing | M |
| TR-03 | TR-01, TR-02 | M |
| TR-04 | TR-03 | L |
| TR-05 | TR-03 | M |
| TR-06 | nothing | M (spike) |
| TR-07 | TR-06 | L |
| TR-08 | TR-04, TR-07 | L |
| TR-09 | TR-08 | M |
| TR-10 | TR-09 | L |
| TR-11 | TR-10 | L |
| TR-12 | TR-10 | L |
| TR-13 | TR-11 (TR-12 for the funky techniques) | L |
| TR-14 | TR-10 (better after TR-13) | L |
| TR-15 | TR-07 | M |
| TR-16 | TR-10 | M |
| TR-17 | TR-14, TR-16 | M |
| TR-18 | TR-16 | S |
| TR-19 | everything | L |

Lanes that can run at once: (TR-04, TR-05) with (TR-06, TR-07); TR-16 to TR-18 with TR-11 to
TR-13. Files many tickets touch, so never two at once: `crates/dj-planner/src/templates.rs`,
`compile.rs`, `sequence.rs`; `crates/dj-server/src/session.rs`; `crates/dj-core/src/analysis.rs`
and `config/`; `crates/dj-cli/src/play.rs`; `schemas/` and `ui/src/api/types.gen.ts`.

**The first audible win is TR-10.** After it, the existing techniques stop producing holes.
Stems-based techniques come after that, on a base that already holds its level.

## 7. Rules for the executor

- Read `AGENTS.md` first. Its rules hold: audio first, real-time code allocates nothing,
  determinism, an ADR for every decision the brief does not cover, small commits, docs and
  golden files updated with the change.
- **Analysis output changes shape several times.** Bump the analyzer version each time, so
  cached analyses are redone, and say so in the commit.
- **Wire types change** (status, feedback, style). Regenerate `schemas/api.schema.json` and
  `ui/src/api/types.gen.ts`, and re-record UI fixtures with `scripts/record-ui-fixtures`.
- **You cannot hear.** Judge with the audit: its numbers, and its report page, which you can
  screenshot with the Playwright already in `ui/` and look at. Never write that something
  sounds good.
- **Real music.** Read it from `DJ_EVAL_MUSIC`, which the owner sets; there is no default.
  Keep every derived file under `target/`. Do not put its path, or any file, album or artist
  name from it, in a commit, doc or test.
- **Running `dj`:** `DJ_HOME` under `target/`, as today. Pass `--models models` (the fetched
  beat model) rather than an empty directory, except in tests of the fallback.
- New ADRs continue from 0022. Suggested: 0022 audit and scorecard; 0023 mix map, mix points
  and the loudness rule (amends 0008, 0014); 0024 stem separators and research-only models
  (amends 0002, 0003, 0005, 0017); 0025 timeline loops, stem-source clips and effects (amends
  0010, 0013); 0026 skip as a request (amends 0015); 0027 transition log and feedback.

## 8. Tickets

### A. Foundations

#### TR-00 · Fix what is broken first · S

**Do.**
- **CI is red on `main`.** `dj serve --seconds N` now counts from process start, so a slow
  analysis uses up the time and the engine quits mid-test
  (`serve_takes_api_commands_saves_the_session_and_resumes`). An untested fix is already in
  the working tree (`crates/dj-cli/src/play.rs`, `crates/dj-cli/tests/live_cli.rs`): the
  clock starts when the first set starts. Verify it, run the live tests, commit.
- **A missing file must not end the engine.** When `MediaCache::ensure` cannot load a track,
  drop that track from the planner's pool, replan, count a plan error, and keep playing. If
  the playing track's file is gone it is already in memory; carry on.
- **The beat model is not optional any more.** `scripts/console` fetches the models
  (`scripts/fetch-models`) when `models/*.onnx` is missing. The status reports which beat
  tracker analysed the library, and the console shows a warning when it is the fallback.

**Done when.** CI is green on `main`. A test removes a queued track's file mid-set and the
set continues. A fresh clone running `scripts/console` analyses with the full model.

#### TR-01 · The audit: measure a transition from its audio · L

**Why.** Everything after this is judged by it.

**Do.**
- A `dj audit` command: given a folder (or a saved timeline), plan a set, render it, and for
  every transition render each song alone with the same automation. The offline renderer
  gains a way to render only chosen clips, with the master limiter bypassed for those passes.
- Compute S1 to S12 and S14 per transition, plus a 0 to 100 summary score for ranking.
- Write under the output folder: `audit.json` (every number and the curves), a
  self-contained `report.html` (per transition: loudness curves of A, B and the sum, low
  band, vocal activity, the automation, and a 40 s audio clip), and `clips/`.
- `--seed` varies the opening track and order so one library yields many different
  transitions; `--style` passes the style value (TR-13).
- The metric functions live in one library module with unit tests on synthetic signals
  (a known 12 dB hole is reported as 12 dB, and so on). TR-09 reuses their definitions.

**Done when.** On the current fixtures the report is produced and its numbers match
hand-computed values in the unit tests. On the album from section 2 it flags the same
transitions for holes and jumps. Rendering and auditing a 45 minute set takes under
2 minutes.

**Touches.** `crates/dj-engine/src/offline.rs`, new `crates/dj-cli/src/audit.rs`, a metrics
module (in `dj-core` if pure, else `dj-cli`).

#### TR-02 · Fixtures that look like real songs, with exact stems · M

**Why.** The fixture generator renders each instrument separately, so it can provide perfect
stems and exact ground truth. Tests of stems-aware planning then need no separator.

**Do.**
- Add a synthetic vocal (a pitched, formant-shaped lead with gaps between lines) to
  `dj-fixtures`, and have every fixture also emit its four stems and a truth file: sections,
  vocal lines, hooks, fade-out start, intro kind.
- New fixtures, at least:

  | Fixture | Shape |
  |---|---|
  | `pop_fade_100` | 2-bar sparse intro, verse/hook/verse/hook/bridge/hook, 12 s recorded fade-out, vocals most of the time |
  | `hiphop_cold_90` | 4-bar beat intro, verses with vocal throughout, cold ending on a hit |
  | `rnb_halftime_70` | Beatless vocal intro, half-time feel, quiet outro |
  | `edm_drop_128` | 16-bar intro, breakdown, build, drop, 16-bar outro |
  | `pop_hook_first_118` | Opens straight on the hook with full vocal |
  | `trap_140` | Half-time drums at 140 (reads as 70), 808 bass sustain |
  | `rock_live_drift_120` | Drifting tempo, no DJ intro, loud to the end |
  | `ballad_beatless_76` | No steady drums for the first minute |

- Keep the existing club fixtures: the new planner must not get worse on them.

**Done when.** The catalog test covers the new fixtures; summed stems equal the mix to within
−60 dB; truth files validate.

#### TR-03 · Gates and the baseline · M

**Do.**
- `crates/dj-cli/tests/acceptance_m8.rs`: audits sets built from the new and old fixtures
  with ground-truth stems and asserts the section 4 gates. Mark it expected-to-fail with the
  failing numbers recorded, and remove that mark ticket by ticket as gates turn green.
- Replace the flawed band in `acceptance_m3.rs` with S1 and S2.
- Give the planner and session test rigs real loudness data.
- `scripts/eval-real`: audits `DJ_EVAL_MUSIC` with several seeds into `target/eval/<date>/`
  and prints an aggregate scorecard with no names. Record today's aggregate in
  `docs/acceptance/m8.md` as the baseline.

**Done when.** The new test fails today for the reasons in section 2, and the baseline is
written down.

### B. Hear the music

#### TR-04 · Beats, downbeats and tempo on real music · L

**Do.**
- Use the full beat model by default; keep the fallback for machines without it, visibly.
- **Tempo octave.** Resolve half and double against a preferred range and the drum pattern,
  and treat a pair at 2:1 as matchable (`consider_half_double` exists in
  `crates/dj-planner/src/tempo.rs`; confirm it covers analysis octave errors).
- **Downbeats.** Six of 14 real tracks fail `meter_confidence`. Improve the vote with the
  backbeat (snare on 2 and 4), bass-note changes and section boundaries; once TR-07 lands,
  run it on the drum and bass stems. Report bar confidence and phrase confidence separately.
- **Phrases.** Derive 4, 8 and 16-bar phrase boundaries; pop and hip-hop phrases are shorter
  than the current 8-bar prior assumes.
- Without ground truth for real songs, measure: agreement between the two model sizes,
  agreement of section boundaries with the bar grid, and the planner's S7 and S8 on rendered
  blends. Write click-track clips for the worst cases into the eval folder.

**Done when.** New fixtures pass tempo, downbeat and phrase truth. On the real set at least
85 % of tracks with steady drums are sync-capable, no tempo is an octave out, and S7 and S8
hold on every synced transition rendered.

#### TR-05 · Key detection that works on songs · M

**Do.**
- Replace or recalibrate the `tonalness` gate; a whole-track chroma flatness of 0.07 rejects
  ordinary songs. Consider estimating key from the harmonic part only, per section, with a
  vote, and reporting a confidence that means something (it is 0.00 on every real track now).
- Build a reference: run an established key finder offline as a developer tool (allowed by
  ADR 0002 if never shipped) over the real set and the key fixtures, and compare. Count
  exact, relative and fifth-related answers.
- Unknown key must cost something in the planner (a prior), not zero.

**Done when.** The 24-key fixture suite still passes. On the real set, agreement with the
reference is at least 70 % exact or harmonically compatible, and no tonal track returns none.

#### TR-06 · Spike: can we run the separation model here? · M

**Why.** Nobody has reported running HTDemucs under `rten`, the project's inference runtime.
A static check found every operator of one ONNX export registered in rten 0.28; that is not
the same as it running, or running fast enough.

**Do.** Measure, on the development Mac, separating a 4-minute stereo track with `htdemucs`:
1. `rten`, from an opset-17 export with the STFT done in Rust outside the graph.
2. A pure-Rust alternative (`candle`, with Metal).
3. ONNX Runtime with CoreML through `ort`, as the comparison. `ort` is banned by ADR 0003.

Record wall time, memory, and whether the output matches the reference implementation
(a developer runs the Python reference offline once; residual below −40 dB).

**Done when.** A written recommendation with numbers. Target: under 60 s per track and under
4 GB. **Stop and ask the owner** if only option 3 meets it, because that reverses ADR 0003
and adds a native library.

#### TR-07 · The stem pipeline · L

**Do.**
- **Separators declare what they give.** Extend `StemSeparator` with an id, which stems are
  really isolated, and a grade: `analysis` or `playback`.
- **`hpss`:** our own harmonic-percussive separator. Analysis grade. Gives a percussive and a
  harmonic part, a low band, and a vocal-presence estimate. Always available.
- **`htdemucs`:** playback grade, four stems, through the runtime TR-06 chose. Stems are
  forced to sum to the mix (the remainder goes into "other"), as ADR 0017 requires.
- **Research-only models.** `models/MANIFEST.toml` gains `ships = false` and a licence note
  for these weights. They are fetched and loaded only with an explicit setting
  (`analysis.stems.allow_research_models`, off by default); a test proves they are refused
  when it is off. Read the licence text again at the source before fetching. ADR 0024 records
  this, says such a model may never be distributed, and names the commercial fallbacks.
- **Run it.** The analysis worker separates after beat analysis and stores with
  `FsStemStore`. `AnalysisProvenance` gains the separator.
- **Storage.** Four float stems are about 340 MB for a 4-minute song. Choose a format with a
  budget of 100 MB per 4-minute track (16-bit, three stems stored and the fourth derived,
  lossless compression) and prove a round trip.
- **Scheduling.** A set starts as soon as beat analysis is done. Separation continues in the
  background, the tracks most likely to play next first. Stems arriving make a track
  `has_stems`; the planner picks that up at the next replan.
- **Playback.** `MediaCache` loads stems for tracks in the engine's window when their clips
  use stem lanes, under a memory budget; over budget, the planner falls back to stemless.
- Vocal activity per section from the vocal stem (`add_vocal_activity` exists, uncalled).

**Done when.** With fixture stems, an end-to-end test stores, loads and plays stems and the
existing vocal handover runs. On the real set, separation completes for every track, stems
sum to the mix within −60 dB, and a set that starts before separation finishes plays without
a fault and starts using stems when they arrive.

#### TR-08 · The mix map · L

**Do.** A new analysis product per track, stored with the analysis:
- **Per-beat tracks:** loudness, low-band level, and the level of each stem (from `htdemucs`
  when present, else the `hpss` estimates, marked as such).
- **Events:** first beat; first vocal; intro kind (beatless, drums only, full band, vocal
  from the start); vocal lines and the gaps between them; hooks (repeated, high-energy,
  usually sung sections); drops and breakdowns; where a recorded fade-out starts, or that the
  ending is cold.
- **Sections** labelled intro, verse, hook, bridge, breakdown, drop, outro, each with a
  confidence. Today's roles are only high or low against the median.
- **Candidate exits and entries** at phrase boundaries across the whole song, each with:
  time and bar, what is sounding (level, drums, bass, vocal, harmony), what the next 8 bars
  hold, and flags such as "after a hook", "vocal just ended", "inside fade-out",
  "drums-only for the next 4 bars".

**Done when.** On fixtures: fade-out start within one bar of truth; vocal lines within one
beat; hooks and intro kinds correct. On the real set: no candidate exit is flagged usable
inside a detected fade-out, and the audit report shows the map over each track's loudness
curve for inspection.

**Touches.** `crates/dj-core/src/analysis.rs`, `crates/dj-analysis/src/describe.rs`,
`structure.rs`, the schema golden files.

### C. Decide like a DJ

#### TR-09 · Predict a transition before choosing it · M

**Do.** A pure function in the planner: given two mix maps, an exit, an entry and a
technique's automation, return the predicted curves through the transition (combined
loudness, low band, each vocal, tonal presence) and from them predicted S1 to S6, S9, S11.
It models gains, the EQ bands, filters and the echo tail as level changes per stem and band.

**Done when.** On fixtures and on the real set, predictions meet S15 against the audit.
Where they miss, the audit report shows predicted against measured curves.

#### TR-10 · Mix points and the loudness rule, for every technique · L

The first audible milestone. No new techniques yet.

**Do.**
- **Exits** come from the mix map, anywhere after a minimum play time, not only the last
  40 %. Hard rules: never inside a fade-out; the outgoing song is at body level (S3). Soft
  preferences: after a hook, at a vocal gap, at a phrase end.
- **Entries** come from the mix map: an intro with a beat when there is one; otherwise the
  top of the first verse or a hook, with enough lead-in for the technique.
- **Cost.** Add the predicted S1, S2, S5, S6, S9 and S11 to the transition cost, and make
  gate violations infeasible when a feasible alternative exists.
- **Shaping.** At compile time, shape both gains so predicted loudness stays level, for all
  techniques. Fix the filter fade so the incoming song rises across the whole fade. Echo-out
  and cut must hand over at matched levels: the incoming song enters where it is at body
  level.
- Retire the cue scoring in `describe.rs` once nothing reads it.

**Done when.** S1 to S4 pass on the fixture suite (including the old club fixtures) and on
at least 95 % of real-set transitions; the baseline comparison in `docs/acceptance/m8.md`
shows holes and jumps gone.

#### TR-11 · Techniques that use the stems · L

Each technique states its musical intent, its preconditions, and what it does bar by bar.
Each has a stemless form or declares that it needs stems.

| Technique | What happens | When |
|---|---|---|
| Vocal-safe blend | Today's bass-swap blend, plus: B's drums enter first, B's vocal stays out until A's has left, mid and high EQ make room | Tempo within range, keys compatible |
| Part swap | Over 16 to 32 beats the songs trade parts: B's drums under A, A's drums out, bass swap on a phrase, then B's music, then B's vocal as A's leaves | As above, both with stems |
| Acapella bridge | A's vocal keeps singing over B's instrumental for a phrase, or B's vocal arrives over A's instrumental before B's music | Tempo within stretch limit, keys compatible or one side drums-only, a vocal line that fits a phrase |
| Echo-out | A's last phrase (with stems, only its vocal) feeds a tempo-synced echo; B drops on its one at body level | Any pair; the default across tempo or key gaps |
| Drop on the one | A cut on a downbeat from the end of A's phrase onto B's hook or first beat | B opens on something strong; both downbeats trusted |
| Half and double time | Beat-matched blend at 2:1 | 70 with 140, 85 with 170 |
| Tempo ride | Tempo moves gradually over 16 to 32 bars around the blend | Gap inside the ramp limit |
| Filter fade | As now, with the fixed envelopes | A beatless passage on one side |

**Do.** Implement each as a planner template compiled to lanes the engine already has
(per-stem gains, three-band EQ, filters, echo). Use the lanes the planner ignores today.

**Done when.** Each technique has a fixture test showing its intent (for example: during an
acapella bridge only one vocal is active and B's drums carry the beat) and passes the gates.
S6 holds on every stems-aware transition.

#### TR-12 · Engine vocabulary: loops, stem-source clips, effects · L

**Why.** Teasing, loop-out, loop-in and "echo only the vocal" cannot be written in today's
timeline.

**Do.**
- **Decide and record (ADR 0025):**
  - *Loops and jumps.* Either several consecutive clips of the same track, or a warp map
    that may jump with a short crossfade inside the deck. Prefer the second if the stretcher
    stays continuous. Prove with a looped fixture: no click above the noise floor and the
    beat still aligned after 16 passes, with and without stretching.
  - *Stem-source clips.* A clip may name the stems it plays, so a song's vocal and its
    instrumental can sit on two decks with separate effects. Measure the error when the two
    halves are stretched separately and summed; if audible, require the split song to run at
    native speed.
  - *The same track twice* in a set (a tease, then the real entry). `Session::check`
    forbids repeats today.
- **Effects, real-time safe:** a reverb send; a brake (the deck slowing to a stop, outside
  the stretcher's 0.5 to 2 range).
- **Techniques unlocked:**

  | Technique | What happens |
  |---|---|
  | Tease | A hook, drum loop or melody of B plays for 4 to 8 bars under A, goes away, and B arrives for real later |
  | Loop-out | A's last 4 bars loop, then 2, then 1, filtered, and B drops |
  | Loop-in | A beat of B loops under A to make the intro B never had |
  | Reset | A brake or an echo wash clears the floor before a song at a very different tempo |

**Done when.** Allocation and real-time tests cover every new path; render speed stays above
20 times real time; each technique has a fixture test and passes the gates.

#### TR-13 · Choosing the next song, and the style value · L

**Do.**
- **Style.** One number from 0 (regular) to 1 (funky), in config, in the status, settable
  with `POST /v1/style`, saved with the session. It sets:
  - how long a song plays (regular: most of it, leaving after the last hook; funky: one or
    two verses and hooks);
  - which techniques are allowed and how often (regular: blends, echo-outs, clean drops;
    funky adds teases, acapella bridges, part swaps, loop-outs, resets);
  - how far tempo and pitch may be pushed.
- **Selection.** Score a candidate by the best transition actually available to it from the
  current song's upcoming exits (using TR-09), not by tempo and key alone. Add: a real
  energy measure from loudness and drum density, tempo routes through half and double time,
  key routes with pitch shift, and whether stems are ready.
- Keep it deterministic for a given library, style and history.

**Done when.** Property tests hold (no repeats, deterministic). On the real set, audits at
style 0, 0.5 and 1 all pass the gates, and median song length and technique mix move with
the style as described.

### D. Skip as a request

#### TR-14 · Skip asks; the DJ answers · L

**Do.**
- **Meaning.** Skip means "leave this song at the next good moment". The DJ searches exits
  from now to `skip_max_wait_s` (60) ahead, with the full technique set, not the express
  one, and chooses exit, target and technique together by cost. Sooner is better only as a
  mild preference.
- **Target.** Re-chosen for that exit: a queued request first; otherwise the best song
  for the new situation, among tracks that can be ready in time (TR-15).
- **Tell the operator.** The acknowledgement and the status say what will happen:
  `pending_skip` with the target, the start time, the technique and a reason ("after this
  hook"). The acknowledged time meets S13.
- **Pressing again means sooner.** A second skip while one is pending moves it to the next
  bar or phrase with a short technique, still never a hard cut. A third does nothing new.
- **During a transition:** finish it at the next bar, musically. Fix the echo-tail case so
  the arriving song is not the one skipped.
- **Just after a transition:** the new song gets a minimum stay before it can be skipped,
  except by "sooner".
- **Record it.** A skip is a signal about the song; log it for TR-16.
- Update the randomized command test and `dj soak` for the new invariants, and ADR 0026.

**Done when.** Fixture tests: a skip pressed mid-verse leaves at the end of the phrase or
hook within 60 s, with a full technique and a re-chosen target; the acknowledgement is
right within 0.25 s; "sooner" starts within 2 bars; skips at random moments keep every
session invariant and pass the gates. A 12-hour soak runs clean.

#### TR-15 · Loading off the control loop · M

**Do.** A loader thread decodes tracks and loads stems the planner asks for, with a
"ready by" estimate the planner can read. The control loop stops decoding (backlog item
"A loader thread for `dj play`").

**Done when.** Command latency stays under 50 ms while tracks load; a skip can target a
track that was not preloaded when it can be ready in time, and never one that cannot.

### E. Console and feedback

> **Superseded on 2026-12-02 by `docs/host/plan.md`.** TR-16 and TR-18 are replaced by FB-01
> to FB-08 there (records, live rating, signals, live measurement, report, benchmark). TR-17's
> rate card is FB-03; its skip part is in the console (ADR 0026); its style slider waits for
> TR-13 and goes into the new control screen (HU-17). Where TR-19 says "run TR-18", run the
> report of FB-06. The text below is kept for the record.

#### TR-16 · Every transition is recorded, and can be rated · M

**Do.**
- Each transition gets an id and a record in `transitions.jsonl`: the two tracks, the
  technique and its parameters, exit and entry attributes, the style value, predicted
  metrics, and whether a skip caused it. The status carries the latest one.
- `POST /v1/feedback`: a transition id, `up` or `down`, reasons from a fixed list, an
  optional note. Stored in `feedback.jsonl`.
- Reasons: too abrupt; too long; vocals clash; off beat; keys clash; volume dipped or
  jumped; cut off a good part; wrong moment; wrong next song; too plain; too busy.

**Done when.** API tests and the schema golden file cover both; records survive a restart.

#### TR-17 · Console · M

**Do.**
- **Skip:** after pressing, the button shows what is coming ("Mixing into X in 0:23, after
  this hook") with a countdown and a "Sooner" action.
- **Rate:** when a transition ends, a card asks how it was: thumbs up, thumbs down, and on
  thumbs down the reason chips. One tap for the common case. It leaves on its own.
- **Technique:** the transition panel names the technique in plain words.
- **Style:** the regular-to-funky slider.

**Done when.** Component tests on re-recorded fixtures; the end-to-end test presses Skip,
sees the countdown, and rates the transition; accessibility checks pass.

#### TR-18 · Reading the feedback · S

**Do.** `dj feedback report`: thumbs by technique, by reason, and against each metric, and
the transitions where the metrics said good and the owner said bad. That list is the work
queue: each entry means a metric is missing or a weight is wrong. No automatic learning yet;
too little data.

**Done when.** The report runs on a sample log and is described in the docs.

### F. Proof

#### TR-19 · Review until it is the best it can be, then hand over · L

**Do.**
1. Run the fixture gates (CI) and `scripts/eval-real` at three style values with several
   seeds each.
2. For the worst ten transitions by score in each run, open the report page, look at the
   curves, find the cause, fix it in the planner or the analysis, and run again. Repeat
   until no gate fails outside the written exceptions and two rounds in a row find nothing
   new to fix.
3. Skips: audit sets with skips pressed at random moments.
4. Soak with skips; the audio check with the console open.
5. Write `docs/acceptance/m8.md`: gates, baseline against final numbers, what was found by
   measurement, known limits. Update the listening checklist with what only ears can judge:
   drum punch through the separator, vocal artefacts, whether a tease feels musical.
6. **Hand over.** Tell the owner it is ready, and how to validate: play their music with
   `scripts/console`, at two or three style settings, press Skip at will, and rate each
   transition. Then run TR-18 on their ratings and work the list.

**Done when.** Every gate in section 4 holds as stated, and the owner has been asked to
validate. Thumbs-down reasons from the owner reopen the relevant ticket.

## 9. Where the executor must stop and ask the owner

| When | Question |
|---|---|
| TR-06, if only ONNX Runtime is fast enough | It needs a native library, which ADR 0003 bans. Allow it for separation? |
| TR-07, before fetching `htdemucs` | The weights are research-only: fine for personal use, never shippable. Confirm, as recorded in ADR 0024 |
| TR-07, storage | Stems take about 100 MB per song under the proposed format. Acceptable for the library size expected? |
| TR-19 | The hand-over itself |

Everything else is the executor's call, recorded in an ADR.

## 10. Risks

| Risk | Handling |
|---|---|
| The separation model does not run, or is too slow, on the project's runtime | TR-06 measures before anything depends on it; stemless techniques stand on their own after TR-10 |
| Separation artefacts (smeared drum attacks, vocal bleed) are audible in playback | The audit cannot hear them. They go on the listening checklist; the planner prefers the full mix whenever stems are not needed |
| Wrong downbeats make a blend land a beat off | S8 and the bar-confidence gate; a track without a trusted "one" gets unsynced techniques only |
| The metrics pass and the owner still dislikes it | That is what TR-16 to TR-18 are for: disagreement becomes a new metric or weight |
| Longer skip windows complicate the session's invariants | TR-14 updates the randomized test and the soak before the behaviour ships |
| Memory with several songs' stems loaded | Budgeted in TR-07, with the stemless fallback |
| Analysis time on a large library | The set starts on beat analysis alone; separation is background and prioritised |
| Scope | TR-10 alone removes the measured fault. Each later ticket adds ability on a base that already passes its gates |

## 11. Sources

Model licences and quality: Demucs README and issue 327 (weights "not covered by the MIT
license"); MUSDB maintainer on commercial inference (sigsep-mus-db issue 87); the Music
Source Separation Training model table; Spleeter's JOSS paper and README; Open-Unmix model
cards; zplane STEMS and AudioShake SDK pages.

- https://github.com/adefossez/demucs
- https://github.com/facebookresearch/demucs/issues/327
- https://github.com/sigsep/sigsep-mus-db/issues/87
- https://github.com/ZFTurbo/Music-Source-Separation-Training/blob/main/docs/pretrained_models.md
- https://github.com/deezer/spleeter/blob/master/paper.md
- https://github.com/sigsep/open-unmix-pytorch
- https://licensing.zplane.de/technology/stems
- https://developer.audioshake.ai/sdk/overview
- https://github.com/robertknight/rten (operator registry, for TR-06)
- https://arxiv.org/abs/2609.04224 (separators and drum attacks)

Technique, for open-format sets:

- Phrasing: https://djtechtools.com/2014/11/16/how-to-dj-101-why-you-must-understand-phrasing/
- Mixing pop, out after the chorus: https://djtechtools.com/2014/04/20/dj-tips-how-to-mix-pop-music/
- Songs without a DJ intro, loops: https://djtechtools.com/2017/09/11/mixing-songs-dont-dj-intro-4-common-techniques/
- Echo-out: https://www.digitaldjtips.com/how-to-use-echo-when-djing/
- The basic transitions, cuts: https://www.digitaldjtips.com/the-only-five-dj-transitions-youll-ever-need/
- Acapella bridges: https://www.clubreadydjschool.com/tribe-talk/mix-tips/dj-transition-techniques-using-acapellas
- Stem mixing: https://virtualdj.com/articles/real-time-stem-mixing-for-better-dj-sets
- Tempo changes: https://www.digitaldjtips.com/7-insider-tips-making-exciting-tempo-changes-djing/
- Energy: https://mixedinkey.com/book/control-the-energy-level-of-your-dj-sets/

## 12. Not in this plan

- Wordplay and tone play (they need lyrics and melody transcription).
- Learning automatically from feedback.
- Scratching.
- A commercially licensed separator; ADR 0024 records the options.
- The library screen, authentication and packaging from the UI plan's "after groundwork".
