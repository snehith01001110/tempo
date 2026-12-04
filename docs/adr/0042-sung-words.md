# ADR 0042: Sung words: measured, not built; if ever built, they stay local

Status: Accepted (2026-12-03). Records AN-07's spike and its go/no-go.

## Context

A link by a word ("…tonight" into a song called "Tonight") needs the words a song sings, with
times. AN-07 allowed a speech model only if a spike measured up on the development Mac: a
title-hit rate of at least 50 % (the share of sung songs whose transcript contains every word
of the title), at most 30 s and 1 GB a song, and clean licences. Lyrics are licensed apart from
recordings, so any transcript must stay on the owner's Mac (`docs/m10/plan.md` section 7).

## What was measured

- **Licences, read at the source.** Whisper's code is MIT (`openai/whisper`, `LICENSE`); its
  README says "Whisper's code and model weights are released under the MIT License"; the
  Hugging Face model cards (`openai/whisper-base`, and the ONNX exports used,
  `onnx-community/whisper-base` and `-small`) say Apache-2.0. Both are on the allow list. The
  model card: trained on 680,000 hours of audio "collected from the internet"; it warns of
  hallucination and repetitive output, and says nothing about singing. That training-data note
  would go to counsel with the others (RL-09).
- **Runtime.** rten has a Whisper example (`rten-examples/src/whisper.rs`, rten 0.28: our
  transform and mel filters, the encoder and the merged decoder as ONNX, greedy decoding with
  timestamps). It runs unchanged on the exports above (their `tokenizer.json` needed one field
  rten's reader requires, `ignore_merges`). No Python, no C++ library: the runtime question is
  answered.
- **Real set** (the 8 songs whose vocal stem the personal build had stored, whole stems at
  16 kHz; transcripts and titles stayed under `target/`, aggregate only; load average 20 to
  62 while other lanes built):

  | Model | Songs with words and a title | Title hits | Time a song | Peak memory |
  |---|---:|---:|---|---|
  | base (74 M parameters) | 8 | 2 (25 %) | 2 to 75 s | 0.69 to 0.93 GB |
  | small (244 M) | 5 (3 transcripts empty) | 2 (40 %) | 10 to 168 s | 1.84 to 1.95 GB |

  Lines that recur at least twice in their song: base 425 of 592, small 144 of 258 (repetition
  is also Whisper's known failure, so this does not separate believed lines from loops).

## Decision

**Not built.** Neither model reaches a 50 % title-hit rate on sung music, and the one that
comes nearest needs twice the memory allowed. Running only inside vocal lines (AN-03) would cut
the time, not raise the hit rate. TX-11 links songs by titles and tags alone
(`TrackAnalysis::title_words`, AN-06).

**If it is tried again** (a model trained for singing, or a later Whisper), these hold:
transcripts are stored in the library only; never exported, never written to a report that
leaves `target/`, never committed; the API and the console show at most the linking words of a
transition (five words), never a line; the model gets a manifest entry with its licence and
training-data note; and the spike's three bars are met first.

## Consequences

- No speech model in either build; no transcript anywhere. The spike's files (models, 16 kHz
  copies of stems, transcripts) were deleted after the numbers were taken.
- A link by a sung word is out of M10's vocabulary; links by title words remain.
