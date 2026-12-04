# MP3 fixtures

Encodes of the synthetic fixture `mp3_source_124` (12 bars at 124 BPM, A minor: a 4-bar kick-only
intro and an 8-bar four-on-the-floor section). Regenerate with `scripts/make-mp3-fixtures`; the
encodes are byte-for-byte reproducible with the LAME version in `ENCODER.txt`.

| File | Encoding | Gapless info | ID3v2 TBPM / TKEY |
|---|---|---|---|
| `mp3_source_124.cbr128.mp3` | CBR 128 kbps | LAME tag (delay and padding) | `124` / `Am` (correct) |
| `mp3_source_124.vbr4.mp3` | VBR `-V 4` | LAME tag | `124.00` / `8A` (correct, number-and-letter key code) |
| `mp3_source_124.cbr128.nolametag.mp3` | CBR 128 kbps, `-t` | none | `248` / `C` (deliberately wrong) |
| `mp3_source_124.cover.mp3` | VBR `-V 4` | LAME tag | none; an embedded 8 × 8 PNG front cover (artwork, ADR 0028) |
| `mp3_source_124.tagged.mp3` | CBR 128 kbps | LAME tag | none; title `Night Drive (Radio Edit) feat. Somebody Else`, album, album artist (`TPE2`), year 2019 and genre `House`, all invented (AN-06) |

`mp3_source_124.truth.json` is the ground truth of the source WAV.

What the tests rely on (verified with ffprobe when the files were made):

- With gapless trimming the two LAME-tagged files decode to exactly the source length:
  1,035,284 frames (23.4758 s at 44.1 kHz), aligned with the source timing. FFmpeg's decoder
  produces exactly that count. The trimmed encoder delay is 1105 frames (25.06 ms).
- The untagged file cannot be trimmed: it decodes to 1,036,800 frames (900 MP3 frames of 1152),
  that is 1105 frames of encoder delay at the start and 411 frames of padding at the end. Beat
  times measured on it are offset by the delay, which is harmless as long as analysis and
  playback decode identically.
- The wrong tags on the third file exist so the analysis report can show tag/analysis
  disagreement (tags are hints only).

LAME (LGPL) is used only as an offline developer tool to produce these files. It is not linked
into or distributed with the product. The audio is our own synthetic material.
