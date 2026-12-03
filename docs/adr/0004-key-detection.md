# ADR 0004: Key detection without S-KEY

Status: Accepted (2026-11-30)

## Context

The brief named S-KEY (Deezer, ICASSP 2025) as the key model, licensed MIT. Verification found:

- The repository code is MIT, but on 2026-10-27 Deezer added to its README: "The MIT license
  **does not** apply to the model weights in skey.pt. You may use the model weights only for
  non-commercial research purposes."
- In deezer/skey issue #5 (closed 2026-11-22), the first author wrote on 2026-11-20: "I confirm
  that the checkpoint must not be used for commercial use since it is trained with Deezer data.
  However, you could train your own model on open-source data if you need a key detection
  model using the training code provided here."
- No ONNX export is published, only a 765 KB PyTorch checkpoint with an nnAudio VQT front end.

## Decision

Ship pure-DSP key detection as the only `KeyDetector`. Do not pursue a license from Deezer.

The detector:

1. Harmonic-percussive separation (median filtering) before chroma, so drums do not smear the
   chroma.
2. Tuning estimation, then chroma (configurable range, default 55 Hz to 2 kHz).
3. Correlation with key templates (Krumhansl-Kessler by default; the profile is a config
   option).
4. Confidence: the share of the track's eight-bar stretches (fifteen seconds without a grid)
   whose own best key is the track's key or its relative (key detector version 3; before, the
   margin between the best and second-best keys).
5. On percussive material (harmonic share below a configured threshold) it reports **no key**
   with zero confidence instead of guessing. The planner then treats key as irrelevant for that
   track. A low confidence is not the same: the planner weighs an unsure key's relation against
   a fixed risk (`planner.key.cost_unsure`), so an unsure clash is not free.

When relative major and minor are the top two within 0.1 correlation, the one whose tonic the
bass plays more in the first bar of each phrase (every fourth bar) wins: templates barely
separate relative keys, and an I-vi-IV-V progression otherwise favours the relative minor
(key detector version 2).

Key and BPM from file tags are stored as hints with their source and shown next to the analysis
in `dj analyze --report`. They never override analysis.

Until key detector version 3 a tonalness gate (one minus the flatness of the whole-track
chroma, at least 0.07) also reported no key. Real songs scored 0.02 to 0.10 (median 0.04, as
low as the atonal fixture), because a song's chords spread its whole-track chroma; it gave 5
of 107 real tracks a key. It was removed (TR-05); the atonal fixtures fall to the harmonic
share.

## Consequences

- On real music, template-based key detection is less accurate than S-KEY reported. The planner
  weights key cost by confidence, and key clashes are on the listening checklist.
- Follow-ups (not scheduled):
  1. **Retraining.** S-KEY's training code is MIT and self-supervised, so it needs only
     unlabeled audio. Training on audio we have rights to would produce weights we can ship.
     This needs a dataset whose license allows commercial use of derived models.
  2. **Other permissively licensed key models**, for example OpenKeyScan or MusicalKeyCNN.
     Before considering any, check the license of the **weights** (not only the code) and the
     terms of the **training data**, and record both in `models/MANIFEST.toml`. Neither has
     been evaluated yet.

## Amendment (2026-12-03, AN-05)

**Notes per beat.** The analysis stores, for every grid beat, the tuning-corrected chroma of
the harmonic part (the median-filter split already used for the key), one byte per pitch class,
scaled across the track so a beat as full as its fullest twentieth reads 255
(`TrackAnalysis::beat_notes`). TX-07 compares these directly; no key name is needed. Per-stem
profiles (vocal; bass plus other) are not built yet: the stems layer is measured streaming,
and a chroma of each stem needs the stem whole or a streaming chroma.

**The key's margin.** `KeyEstimate::margin` is the best key's correlation less the second
best's. `confidence` keeps its meaning (the share of eight-bar stretches that agree): the
planner prices keys by it, and how an unsure key is priced is TX-01's.

**The steps the plan listed, measured.** Tuning before folding, the harmonic part only and the
bass counted once more were already in key detector version 3. On the fixtures the key is exact
on 49 of 49 pitched fixtures, before and after; on the real set no file carries a key tag (0 of
107), so agreement with tags cannot be measured, and the remaining steps (mode from the bass
and the third) were not added: nothing could show that they help. The key detector version is
unchanged (its decisions are).

**No key.** 5 of 107 real tracks report none: their harmonic share is 0.06 to 0.17 (gate 0.2)
and the best key fits their pitch classes with a correlation of 0.25 to 0.29, against 0.67 to
0.86 for sampled tracks that have a key and 0.56 for the atonal fixture. By these measures they
are not tonal; whether they sound so is on the listening checklist.

**Follow-up 2, checked (half a day).** OpenKeyScan (code MIT, extends MusicalKeyCNN) and
MusicalKeyCNN (code MIT): neither states a licence for its trained weights, and both train on the
GiantSteps MTG key dataset, whose annotations are listed as CC BY-SA 4.0 by a third-party loader
and whose audio is two-minute excerpts of commercial EDM releases with no stated terms. Neither
chain is clean, so neither is adopted and neither was run.
