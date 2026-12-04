# A licensed stem splitter: what to ask a vendor (ST-06)

Status: prepared for the owner, 2026-12-03. Nothing here is signed, ordered or requested; no
vendor has been contacted. Not legal advice: counsel reads any contract (`questions-for-counsel.md`).

## Why

The sellable build has no splitter that plays audio. Every open four-stem model with usable
quality was trained on data whose terms forbid commercial use, including running the trained
model (ADR 0024, `docs/m10/plan.md` section 2.4). Until a splitter is cleared, the sellable
build hears the music through Apple's Music Understanding framework (activity only, no audio,
macOS 27 and later) and plays every technique in its stemless form. Mashups, vocal swaps and
teases without the vocal arrive when a splitter that may ship is in place.

## The seat

A licensed splitter drops in behind `StemSeparator` (`crates/dj-analysis/src/traits.rs`) and is
chosen with `analysis.stems.separator = "licensed"`, which today answers "no licensed separator
in this build". Everything after separation is already built and does not change: the stem
store (three stems stored as 16-bit FLAC, the fourth derived so the four sum to the file,
ST-03), the stems layer and activity (ST-04, AN-03), the background job (ADR 0043) and the
planner's stem techniques.

What the implementation declares (ADR 0024):

| Field | Value |
|---|---|
| id | `licensed:<vendor>:<sdk version>:<model hash>`: stems made by another version are made again |
| stems | the ones it really isolates; at least vocals, drums and bass (`other` is derived) |
| grade | `playback` |
| may ship | yes, only once the contract below is signed |

## What the library must offer

1. **Four stems from a file**, at least vocals, drums and bass, offline, for a whole song (not
   only a real-time stream), at the file's sample rate or with a stated resampling.
2. **On-device on Apple Silicon**, macOS 13 or later, no network call during separation.
3. **Callable from C** (a C header and a static or dynamic library, or a framework with a C
   entry point). Swift or Objective-C only is workable through the same kind of bridge as
   Apple's framework (`crates/dj-cli/swift/`), at more cost.
4. **Redistributable** inside a signed, notarized app sold by direct download, with the model
   files either inside the bundle or fetched from a mirror the owner controls (RL-02).
5. **Deterministic**: the same file and settings give the same stems (or a stated bound),
   because the analysis cache and replays depend on it.
6. **Within the 8 GB budget**: separation at most 1.5 GB resident and at most 60 s for a
   4-minute song on an M1 with 8 GB (`dj bench separation` measures this; the personal build's
   splitter takes 41 s and 1.03 GB on the development Mac).
7. **Stems that sum to the mix**, or a library that does not mind that the fourth stem is
   derived as the file minus the other three.

## What the owner should ask for

- **A written warranty and indemnity on the training data**: that the models were trained only
  on audio the vendor had the right to use for this purpose, and that the vendor defends and
  indemnifies the owner if that is challenged. This is the reason for buying rather than using
  open weights.
- **Activation that works offline**: no licence server on the critical path; a set must start
  with no network. A per-seat key checked locally is fine (RL-08 has the app's own licence
  file).
- **The price**: per seat, per year, or a flat fee; minimums; what happens at a few hundred
  seats and at tens of thousands.
- **Size and speed on an 8 GB Mac**: model size on disk, peak memory and time for a 4-minute
  song on the smallest supported Mac; whether it uses the Neural Engine, the GPU or the CPU.
- **Which stems, and their quality on drum attacks and vocal bleed**, with a trial build to
  measure against the fixtures (`dj bench separation`, the fixtures' exact stems) before
  signing.
- **Patents**: whether the vendor's terms cover, or exclude, patents on stem-based DJ mixing
  (reported to be held by a DJ software maker; counsel checks before stems ship in a product).
- **Updates**: how model updates are delivered, and whether an old model stays licensed (stems
  are keyed by model hash; a forced update re-separates every library).
- **Term and exit**: what happens to installed copies if the contract ends.

## The vendors found (2026-12-03, from their own pages)

| Vendor | What its page says | Access |
|---|---|---|
| AudioShake (Local Inference SDK, `developer.audioshake.ai/sdk/overview`) | Runs "directly on-device — no network calls, no cloud processing"; macOS on ARM and x86_64 with Metal and the Neural Engine, also iOS, Windows, Linux, Android; file-to-file and streaming interfaces; an encrypted model file with a client id and secret. Languages, stems and terms are not on the page. A DJ app (djay) is reported to use it | "Request SDK access" by e-mail |
| zplane (STEMS, `licensing.zplane.de/technology/stems`) | Six stems (vocals, bass, drums, guitar, piano, other), CPU only, "approximately 12 times real-time on an Apple Silicon M1" (PRO); an EFFICIENT variant at about 34 times; aimed at real-time use; SDK documents as PDFs | Contact page; terms not public |
| LALAL.AI (Local Processing SDK, `lalal.ai/local-processing-sdk/`) | A C API ("call it from C++, Rust, … Swift … or any language that can call C"); Apple Silicon on macOS 13.3 or later with Core ML or the CPU; vocals, drums, bass and piano (guitars listed as in development); "does not send your audio to our servers"; a streaming and a file mode; no per-minute fees, pricing per project, a free evaluation build | Access form, then an evaluation build |
| Music.AI (embedded SDK, `music.ai/embedded-ai/`) | On-device and embedded models including stem separation; runs "with or without an internet connection"; claims a catalogue of licensed material and "ethically trained models"; chipsets from Apple and others | Contact sales |

LALAL.AI's C API and its stated Apple Silicon support make it the closest fit to the seat as
built; AudioShake has the strongest reported use in DJ software. Neither claim has been tested.

## Spleeter: the open question

Spleeter (Deezer) is the only open model with a plausible paper trail: its paper describes the
source code and the pre-trained models as distributed under MIT, while its README states a
licence for the code only. The question "can the weights be used commercially?" has been open
on its issue tracker (issue 898) since April 2024 with no answer from the maintainers, who have
said licensing questions must come from a person. Its quality is analysis grade. To use it, the
owner (not an agent) writes to Deezer and gets the answer in writing; until then it is treated
as research-only like the others.

## What happens when one is signed

1. Counsel reads the contract; the owner records the decision in ADR 0024's follow-up.
2. The vendor's library and model go in `models/MANIFEST.toml` with their licence and the
   training-data warranty (ADR 0002, 0005), and the library passes `cargo deny check` or its
   own notice in `THIRD-PARTY-NOTICES` (RL-03).
3. An implementation of `StemSeparator` with the id above; `analysis.stems.separator =
   "licensed"` selects it; `dj bench separation` must pass; the release script (RL-11) checks
   the declaration says it may ship.
