# Questions for counsel

> **DRAFT for review by a lawyer; not legal advice; not in force.**
> Written 2026-12-03 by a coding agent for the owner and counsel (M10, RL-09). Each question
> comes with the facts gathered so far. Facts about the software are traced to the code at
> commit 979b4f1 or to a ticket that will change them. Facts about the world carry their
> source; "read at the source" means the agent opened that page on 2026-12-03, and
> "(unverified)" means it did not or could not, so counsel should not rely on it.

The software: an automatic DJ for Apple Silicon Macs. It analyses a folder of the user's own
audio files, plans a set and mixes it live, steered from a console in a browser window (later
an app window). The owner plans to sell it by direct download from their own website with a
licence file (`docs/m10/plan.md` section 1). Nothing has been sold or distributed.

## 1. The Beat This! model's training data

**Question.** May a product sold to the public ship the Beat This! beat-tracking weights, given
the upstream note about its training data? If not, or not without steps, what steps?

**Facts.**
- The model finds beats and downbeats. It runs on the user's Mac; nothing is sent anywhere.
- Code and weights are MIT-licensed. The upstream README says, verbatim (read at the source,
  `https://github.com/CPJKU/beat_this`, and recorded in `models/MANIFEST.toml`):
  > "The code and the published model weights are released under the MIT license. Note that
  > some of the training files are fully copyrighted or under limited Creative Commons
  > licenses, and it is up to the user to assess whether this may impact their use case."
- The weights the project uses were converted to ONNX by a third party (`danigb/beat-this-rs`,
  MIT) from the CPJKU checkpoints `small1` and `final0`, "trained on all data except GTZAN"
  (manifest). The files are pinned by SHA-256 hash.
- Without the model, a signal-processing beat tracker with no trained weights takes over. RL-02
  measures what the product loses in that case (recorded in `docs/acceptance/m10.md`).
- Reported cases on training data and fair use (Thomson Reuters v. Ross, Third Circuit, 2026,
  `plan.md` section 11) (unverified).

## 2. Patents on stem-based DJ mixing

**Question.** Before the product separates songs into stems (vocals, drums, bass, other) and
mixes with them, does it risk infringing these patents, and what design or licence would
avoid that?

**Facts.** Read at the source on Google Patents on 2026-12-03 (Google marks legal status as an
assumption, not a legal conclusion):

| Number | Title (as listed) | Assignee | Filed | Status listed |
|---|---|---|---|---|
| US 10,887,033 B1 | Live decomposition of mixed audio data | Algoriddim GmbH | 2020-05-29 | Active, expiry about 2040-04-30 |
| US 11,216,244 B2 | Method and device for processing, playing and/or visualizing audio data | Algoriddim GmbH | 2020-06-03 | Active |
| US 11,347,475 B2 | Transition functions of decomposed signals | Algoriddim GmbH | 2021-06-09 | Active, expiry about 2040-03-06 |
| US 12,461,704 B2 | AI-based DJ system and method for decomposing, mixing and playing of audio data | Algoriddim GmbH | 2020-03-06 | Granted 2025-11-04, expiry about 2040-05-23 |

- Claims were not read; only titles and abstracts. Family members in other countries were not
  searched.
- Today no stem separation is in the product: `has_stems` is hard-coded false
  (`crates/dj-cli/src/library.rs`). M10 adds separation in the personal build only, with
  research-only weights that are never distributed (`plan.md` section 5, ADR 0024 when
  written). The sellable build has no splitter that produces audio until the owner licenses
  one (ST-06). Its stem-free techniques use whole-song EQ, filters and level.
- The sellable build may use Apple's Music Understanding framework (macOS 27) to learn when
  vocals are active, without producing separated audio (ST-06; not yet built).

## 3. Decoding AAC

**Question.** Does the product need an AAC patent licence if (a) it bundles an AAC decoder, or
(b) it decodes AAC only through the decoder that ships with macOS?

**Facts.**
- Until RL-01 every build bundled an AAC-LC decoder: the Rust crate `symphonia` with its
  `aac` feature.
- Since RL-01 (ADR 0039) every build decodes AAC (and ALAC) through Apple's AudioToolbox, the
  decoder that ships with macOS, and symphonia is compiled without `aac`: no AAC decoder is in
  the binary of the sellable build, and a test reads the build's dependency features to keep it
  so. A feature that adds symphonia's AAC decoder back exists for systems without AudioToolbox;
  no distributed build enables it.
- Via LA's AAC FAQ (read at the source, `https://www.via-la.com/licensing-2/aac/aac-faq/`): "An
  AAC patent license is needed by manufacturers or developers of end-user encoder and/or
  decoder products", and incorporating a component or implementation "would require that the
  party incorporating such a component or implementation into its end-user product obtain a
  license". The FAQ does not address software that calls a decoder supplied by the operating
  system on Apple platforms. Per-unit fees are on Via LA's AAC programme page, starting at
  US$0.98 a unit for the first 500,000 units a year (as summarised from that page; counsel
  should read the table).
- The product never decodes files protected by DRM: since RL-01 it recognises them from their
  own bytes (`.m4p`, or an MP4 audio sample description of type `drms` or `enca`) and refuses
  them before any decoder reads them.

## 4. The EULA, the privacy statement and the terms of sale

**Question.** Please correct and complete `eula-draft.md`, `privacy-draft.md` and
`terms-of-sale-notes.md` (this folder) for a worldwide direct sale, and say which law should
govern.

**Facts.** The privacy facts are traced to the code in `privacy-draft.md`. The app makes no
outbound connection today and has no telemetry. A merchant-of-record provider is the working
assumption for tax and consumer rules (`terms-of-sale-notes.md`).

## 5. Stem export, recording and sharing mixes, and sung words

**Question.** Which of these features, if added, would create exposure for the seller, and on
what terms could they be offered: exporting separated stems; recording a set to a file;
sharing a recorded mix; showing or using the words sung in a song?

**Facts.**
- None of these exists. `plan.md` section 10 keeps exporting stems, recording a set to a file
  and showing lyrics out of M10 because each raises a rights question.
- AN-07 (a time-boxed spike) may recognise sung words with Whisper (code and weights MIT; the
  licence read at the source, `https://github.com/openai/whisper/blob/main/LICENSE`, "Copyright
  (c) 2022 OpenAI") to link songs by a word. If built, the words stay on the Mac and are never
  shown as lyrics (`plan.md` reserves ADR 0042, "sung words stay local").
- A German court case on lyrics and a language model (GEMA v. OpenAI, `plan.md` section 11)
  (unverified).

## 6. Ownership of the code, given AI co-authors

**Question.** Who owns the copyright in this code, and is anything needed (assignments,
records of human contribution) before it is sold, licensed or relied on in a dispute?

**Facts.**
- At commit 979b4f1 the repository has 138 commits; 137 carry a
  `Co-Authored-By: Claude …` line in their message (counted with `git log`). Most code was
  written by a coding agent (Anthropic's Claude) under the owner's direction, from plans the
  owner approved.
- The US Copyright Office has published guidance on works containing AI-generated material
  (policy statement of 16 March 2023) and a report on copyrightability (Part 2, 29 January
  2025) (dates read at the source, `https://www.copyright.gov/ai/`; their conclusions were not
  read for this draft).
- `Cargo.toml` declares `license = "LicenseRef-Proprietary"` for every crate; there is no
  licence file (see question 7).
- Third-party code keeps its own licences (`THIRD-PARTY-NOTICES`, RL-03).

## 7. The repository's licence and visibility

**Question.** See `repository-licence-options.md`. Which path suits a product sold later, and
what must happen first?

**Facts.** The repository is public on GitHub, created 2026-12-01, with no licence file, no
forks and no stars as of 2026-12-03 (GitHub API). Its history is public.

## 8. Key notation

**Question.** May the product show keys as 8A-style codes (1A to 12B), and may it use the word
"Camelot"?

**Facts.**
- Today the API field is named `camelot` and the UI shows 8A-style codes
  (`schemas/api.schema.json`, `docs/api.md`, `dj_core::music`, twelve UI files).
- RL-04 (planned) renames the field to `key_code`, shows musical names and Open Key codes
  (1m to 12m, 1d to 12d) by default, and keeps 8A-style codes as an option that is off in the
  sellable build until counsel answers.
- That "Camelot" is a registered mark of Mixed In Key LLC is reported only by third-party
  aggregators; a search found a "CAMELOT WHEEL" filing listed by an aggregator and no record at
  the USPTO itself (unverified).
- Since RL-04 the word is in nothing the product shows or writes. The engine binary still holds
  the lowercase field name once, as a read-only alias that lets records written before RL-04
  (on the owner's own Mac) load; it is never displayed, sent or written (ADR 0048). Is reading
  an old local file's field name a use of the mark at all? If yes, old records can be rewritten
  once on first run and the alias removed.

## 9. Export classification

**Question.** What is the product's export classification (for example EAR99 or 5D992), and is
any filing needed before selling it worldwide?

**Facts.**
- The binary today contains no encryption for data confidentiality: no TLS library and no
  cipher (`cargo tree -p dj-cli`): hashing (`blake3`, `sha2`, and `sha1` for the WebSocket
  handshake) and a seeded random-number generator only.
- Planned: Ed25519 signatures to verify licence files (RL-08) and update packages (RL-07,
  Sparkle), and HTTPS for update checks only, through macOS's own networking.
- BIS's page on cryptography for data confidentiality (read at the source,
  `https://www.bis.gov/learn-support/encryption-controls/cryptography-for-data-confidentiality`)
  says cryptography used only for authentication, digital signatures, data integrity,
  non-repudiation or digital rights management is not "cryptography for data confidentiality",
  that "The use of cryptography limited to a-g listed above, results in a classification of
  the product NOT in 5A002.a", and that a product not described in any other category "can be
  classified as EAR99". Whether HTTPS for update checks changes the answer is the question.

## 10. Exposure from the training data of any shipped model

**Question.** Beyond question 1, what exposure does the seller take on by shipping any model
trained on data it did not license, and what record should be kept?

**Facts.**
- `models/MANIFEST.toml` keeps, for each model: code licence, weights licence, source URL,
  hash, the training-data note, and (RL-02) whether it may ship.
- Open four-stem separation weights are trained almost entirely on MUSDB18. Its maintainer,
  asked whether the dataset's restrictions apply to commercial inference with a pretrained
  model, answered "yes, they are" (read at the source,
  `https://github.com/sigsep/sigsep-mus-db/issues/87`). Demucs's author: "The model weights are
  not covered by the MIT license, and are provided only for scientific purposes" (read at the
  source, `https://github.com/facebookresearch/demucs/issues/327`). These weights are used only
  in the personal build and never distributed.
- Vendor liability: Cox v. Sony (US Supreme Court, 2026, `plan.md` section 11) (unverified).

## 11. The product name

**Question.** Is the chosen name clear to use as a trade mark in the markets sold into?

**Facts.** No name is chosen. RL-04 puts the name in one constant on each side so it is one
change. The state folder is named `dj` and stays so until a migration is written.
