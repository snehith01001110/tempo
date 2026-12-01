# MP3 fixtures

Encodes of the synthetic fixture `mp3_source_124` (12 bars at 124 BPM, A minor: a 4-bar kick-only
intro and an 8-bar four-on-the-floor section). Regenerate with `scripts/make-mp3-fixtures`; the
encodes are byte-for-byte reproducible with the LAME version in `ENCODER.txt`.

| File | Encoding | Gapless info | ID3v2 TBPM / TKEY |
|---|---|---|---|
| `mp3_source_124.cbr128.mp3` | CBR 128 kbps | LAME tag (delay and padding) | `124` / `Am` (correct) |
| `mp3_source_124.vbr4.mp3` | VBR `-V 4` | LAME tag | `124.00` / `8A` (correct, Camelot notation) |
| `mp3_source_124.cbr128.nolametag.mp3` | CBR 128 kbps, `-t` | none | `248` / `C` (deliberately wrong) |

`mp3_source_124.truth.json` is the ground truth of the source WAV.

What the tests rely on (verified with ffprobe when the files were made):

- With gapless trimming the two LAME-tagged files decode to exactly the source length, 23.4758 s
  (1,035,282 frames at 44.1 kHz), aligned sample for sample with the source timing. The
  encoder delay is 1105 samples (25.06 ms).
- The untagged file cannot be trimmed: it decodes to about 23.510 s with the encoder delay
  still at the start. Beat times measured on it are offset by that delay, which is harmless as
  long as analysis and playback decode identically.
- The wrong tags on the third file exist so the analysis report can show tag/analysis
  disagreement (tags are hints only).

LAME (LGPL) is used only as an offline developer tool to produce these files. It is not linked
into or distributed with the product. The audio is our own synthetic material.
