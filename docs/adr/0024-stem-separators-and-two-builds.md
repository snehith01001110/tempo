# ADR 0024: Stem separators, research-only models and the two builds

Status: Accepted (2026-12-03). Amends 0002, 0003, 0005, 0006 and 0017. Amended the same day
(owner request): both builds are the same Mac app; the personal one is never distributed
("The personal build is an app too", below).

## Context

Stems make the transitions the owner asked for in M10 (mashups, vocal-aware mix points, stem
blends). No open four-stem weights have a clean chain for sale: the dataset nearly all of them
train on (MUSDB18) is read by its maintainers as forbidding commercial inference, and the
Demucs author says its weights "are provided only for scientific purposes"
(`docs/m10/plan.md` section 2.4, `models/licenses/htdemucs-weights-research-only.txt`).

The owner decided (2026-12-02, `docs/acceptance/m8.md`; 2026-12-03, `docs/m10/plan.md`
section 1) that there are two builds: a personal one that may use the best research-only
splitter on the owner's Mac, and a sellable one that uses only cleared components. They must
not leak into each other. This ADR was reserved in M8 and written in M10 (ST-01).

## Decision

**Separators are a boundary with several implementations.** Each implements `StemSeparator`
(`dj-analysis`) and declares (`dj_core::stems::SeparatorDeclaration`):

- an **id**: name, weights hash prefix and the version of its own code. Stems and everything
  computed from them are keyed by it;
- the **stems it really isolates** (a stem it does not list is never taken from it);
- a **grade**: `analysis` (good to measure from: activity, levels, notes) or `playback` (good
  to be heard rebalanced);
- whether it **may ship**: code, weights and training data all cleared.

**Research-only weights** (HTDemucs, SCNet and any other trained on data whose terms forbid
commercial use) may be used on the owner's Mac and may never be distributed. Two locks, both
needed:

1. **Compile time.** The cargo feature `research-models`, off by default, on `dj-analysis`
   and passed through by `dj-cli`. Research-only manifest entries live in a second file,
   `models/MANIFEST.research.toml`, embedded only with the feature, together with the
   separators that use it. Without the feature they are not in the binary: a test reads the
   built `dj` binary and fails if any research entry's hash or address is in it
   (`crates/dj-cli/tests/research_wall.rs`), and CI runs it on the default build.
2. **Run time.** The setting `analysis.stems.allow_research_models`, off by default. With the
   feature and the setting off, `ModelStore` refuses research entries
   (`ModelStore::with_research_models`).

The main manifest (`models/MANIFEST.toml`) stays what every build embeds; its tests (licences
on the allow list, licence texts present) guard it unchanged, and another test proves no
research entry, hash or file name is in it. Research entries carry the same provenance record
(RL-02) with `ship = "no"`, `sets = ["research"]` and a `LicenseRef-` weights licence: there is
no allow-list licence for them, which is why they are in the other file.

`scripts/fetch-models --set research` fetches them from their source at the pinned hash after
printing the terms; it ignores `DJ_MODELS_BASE_URL` (research weights never go on a mirror).
`scripts/console --research` builds with the feature and turns the setting on for that run;
`scripts/app --personal` builds the same as an app (below). A release cannot be built with the
feature (RL-11's release script refuses it, and refuses the personal app).

**The two builds** (`docs/m10/plan.md` section 5):

| | Personal build | Sellable build |
|---|---|---|
| Made with | `--features research-models` and `analysis.stems.allow_research_models = true` | default features |
| As an app | `scripts/app --personal`: "<name> Personal", bundle id `<id>.personal`, ad hoc only | `scripts/app` (and `scripts/release`) |
| Splitter | `htdemucs` on rten (playback grade); others on trial (ST-02) | none that plays audio until the owner licenses one or clears open weights; a seat behind `StemSeparator` (ST-06) |
| Vocal awareness | from the vocal stem | Apple's Music Understanding activity analysis (analysis grade, macOS 27; ST-06), else none |
| Distribution | never | signed and notarized when the owner has an account |

**The personal build is an app too** (owner request, 2026-12-03: "so the user version is on a
website and the paid version is an app? they should both be the same"). Until then the personal
build ran only as `scripts/console --research`, an engine and a browser tab, while the app
(ADR 0040) was the sellable build alone. Now both are the same Swift shell and the same engine
code; `scripts/app --personal` differs only in what this ADR allows the personal build:

- the engine is built with `--features research-models`, and the bundle carries
  `Resources/config.toml` with `analysis.stems.allow_research_models = true`, which the shell
  passes to the engine with `--config` when the bundle has one (the sellable bundle has none);
- the models are the `ship = "yes"` ones, the Beat This! small and full weights (`counsel`;
  required) and the research-only ones `models/` has (htdemucs; optional), each checked against
  its hash, with their licence texts and both manifests;
- it is named "<name> Personal" with the bundle identifier `<id>.personal`, and keeps its
  state in `~/Library/Application Support/dj Personal` (`DJStateFolder` in its `Info.plist`;
  `DJ_HOME` still wins), so it sits beside the sellable app without sharing a library, set log
  or ratings;
- it says what it is: "Personal build — not for distribution" in the About window and in the
  console's Health sheet (`personal_build` in `GET /v1/library`, true when the engine was
  built with `research-models`, so `scripts/console --research` shows it too).

The wall stays where it was and gains a check at the bundle. `scripts/app --personal` refuses
`--sign` (ad hoc only, never a Developer ID), writes empty update settings whatever the
environment says, and the shell never starts the updater in a personal bundle.
`scripts/release` refuses `--personal`, and before any disk image is made it runs the wall on
the built bundle (`scripts/release --check APP`, which every sellable `scripts/app` build also
passes): it refuses a bundle whose build kind is not `sellable`, whose identifier ends in
`.personal`, that carries a `config.toml`, whose engine holds a research-only model's hash, or
that holds any model file not marked `ship = "yes"`. `crates/dj-cli/tests/app_wall.rs` proves
each refusal on bundles made by hand; `scripts/app-check --personal` runs the app end to end and
proves the wall refuses the real one.

Routes to stems in a sellable build, none taken yet: a licensed on-device library (vendors in
`docs/release/stem-vendors.md`, ST-06); Spleeter once a person has cleared its weights with
Deezer; training our own on licensed multitracks (not in M10). A set never depends on stems
being ready, in either build.

**Storage** (ST-03; replaces ADR 0017's raw float files). Vocals, drums and bass are stored as
16-bit FLAC (`flacenc`, pure Rust, Apache-2.0) at the file's own sample rate, each scaled by its
peak when that exceeds full scale so nothing clips; `other` is never stored: loading derives it
as the decoded file minus the three, so the four sum to the file sample for sample whatever the
separator did. Entries live under `<state>/stems/v2/<separator id>/<content hash>/`, with an
`entry.json` written last (an entry without it does not exist) and a `used` time. Entries of an
older format are made again, not migrated. `library.stems.cache_gb` (default 20) caps the
store: over it the entries used longest ago are deleted, never those of tracks in the current
plan. FLAC files are padded to whole 4,096-frame blocks: symphonia cannot sync on the short last
block `flacenc` writes (found in ST-03; `entry.json` holds the true length). A separator can
also write an entry as it goes (`FsStemStore::writer`, ST-02): each 4,096-frame block is
encoded and only its bytes kept; since the peak is not known in advance, streamed stems are
quantized at twice full scale (`STREAM_SCALE`, recorded in `entry.json` like any scale).

**The `htdemucs` splitter** (ST-02, `crates/dj-analysis/src/htdemucs.rs`, feature
`research-models`). The network is the ONNX export of `HRSadeghi/demucs-onnx` (MIT code,
research-only weights) run on rten; the short-time transform, its inverse, the global
normalisation and the overlap-add of 7.8 s chunks (stride 5.85 s, demucs' triangular
cross-fade) are ours, ported from that project's MIT host code with its notice. Output is
handed on front to back (`HtDemucs::separate_into`): for a 44.1 kHz file it goes straight into
the store, so memory is the model (about 1 GB with its working space), the decoded file and
one chunk. Files at other rates are collected and resampled whole (memory grows with length;
owed). Inference runs on its own pool of `analysis.stems.threads` threads (default 6, the
development Mac's performance cores); stems were bit-identical across runs and across 4, 6
and 8 threads. The separator id is `htdemucs:<weights hash prefix>:<SEPARATOR_VERSION>`, stored
in each entry. `dj separate` (personal build only) separates files into a store; `dj bench
separation` holds it to 60 s and 1.5 GB for a 4-minute song.

**SCNet** (trial, ST-02): the int8 ONNX export `audiojs/scnet` (MIT code and weights, trained
on MUSDB18-HQ, so research-only by the rule above) loads on rten 0.24 only after its five
float16 tensors are widened (rten 0.24 has no float16), and then runs: 2.6 s per 11 s segment
on 4 threads, 713 MB peak. Its host code (transform without a window, 11 s segments) is not
written; it is not a separator yet.

**Amendments.**

- **0002:** the "HTDemucs pretrained weights" exclusion becomes: research-only weights are
  banned from anything distributable and allowed only behind `research-models`.
- **0003:** a separator may depend on `rten` directly (same version as beat-this's, so one
  runtime), and only behind `research-models` while every separator is research-only.
  `ort` stays banned.
- **0005:** a second manifest for research-only files, same record, same verification;
  `fetch-models --set research`.
- **0006:** `analysis.stems` is in `AnalysisConfig` but not in its fingerprint: the separator
  choice and the research switch must never redo the beat analysis, and stem products are
  keyed by the separator id. The fingerprint is now taken over the JSON value with sorted keys
  and `stems` removed (this changed the default fingerprint once).
- **0017:** "No implementation ships" now reads: none ships in the sellable build; the
  personal build has research-only ones. Storage is as above, not one float file per stem. Wiring a separator into analysis and playback
  follows (ST-02 to ST-05).

## Consequences

- `cargo build --workspace` and every release build contain no research-only model. CI's
  test jobs run with `--all-features` (the personal build's code is tested); a separate step
  runs the wall tests with default features.
- Anyone adding a model trained on restricted data adds it to `MANIFEST.research.toml`, never
  to `MANIFEST.toml`.
- Stems from a research separator stay on the owner's Mac in the stem store, keyed by its id.
