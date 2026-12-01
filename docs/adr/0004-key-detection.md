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
4. Confidence from the margin between the best and second-best keys.
5. On percussive or atonal material (harmonic share or tonalness below configured thresholds)
   it reports **no key** with zero confidence instead of guessing. The planner then treats key
   as irrelevant for that track.

When relative major and minor are the top two within 0.1 correlation, the one whose tonic the
bass plays more in the first bar of each phrase (every fourth bar) wins: templates barely
separate relative keys, and an I-vi-IV-V progression otherwise favours the relative minor
(key detector version 2).

Key and BPM from file tags are stored as hints with their source and shown next to the analysis
in `dj analyze --report`. They never override analysis.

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
