# AAC and ALAC fixtures

Encodes of the synthetic fixture `mp3_source_124` (the source of the MP3 fixtures: 12 bars at
124 BPM, A minor) by the system's own encoder, `afconvert`. Regenerate with
`scripts/make-m4a-fixtures` (macOS only); `ENCODER.txt` names the system that made them.

| File | Encoding |
|---|---|
| `mp3_source_124.aac128.m4a` | AAC-LC, 128 kbps, stereo |
| `mp3_source_124.heaac48.m4a` | HE-AAC (spectral band replication), 48 kbps, stereo |
| `mp3_source_124.alac.m4a` | ALAC (lossless), mono mixdown |

`mp3_source_124.truth.json` is the ground truth of the source WAV.

What the tests rely on (ADR 0039):

- Each file carries a packet table (priming and remainder frames); decoded through AudioToolbox
  each is exactly the source's length, 1,035,284 frames at 44.1 kHz.
- No tags are written.
- Protected files are made in the tests from these, by changing the sample description's type
  to `drms` or `enca`; none is committed.

The audio is our own synthetic material; `afconvert` is a tool of the operating system, used
here offline.
