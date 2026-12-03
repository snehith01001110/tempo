# A model mirror the owner controls

Status: prepared 2026-12-03 (M10, RL-02). Nothing has been uploaded anywhere; uploading is the
owner's (`docs/m10/plan.md` section 8).

## Why

`scripts/fetch-models` downloads the model files from other people's servers: a pinned commit
of a third party's repository, and one mutable GitHub release asset (`beat_this.onnx`, whose
hash is the only pin). Either can disappear. A release should fetch from a place the owner
controls, and the app bundle should carry the shippable models inside it so that a buyer's Mac
fetches nothing (RL-06).

## How the fetch script uses a mirror

```bash
DJ_MODELS_BASE_URL=https://models.example.com/dj/v1 scripts/fetch-models --set small
```

- With `DJ_MODELS_BASE_URL` set, each file is fetched from `$DJ_MODELS_BASE_URL/<file>`,
  instead of the entry's `url`. The SHA-256 and size in `models/MANIFEST.toml` are checked
  exactly as before, so a mirror needs no manifest change and cannot serve a different file.
- It must start with `https://`, or `file://` for a local copy (used to test the script).
  Anything else is refused. Redirects are followed only to `https://`.
- Unset (the default), the manifest's own sources are used.
- It is a setting, never a default in the repository: no host is named here because none
  exists yet.

## What to upload

A flat folder. File names must be exactly these (the script appends the file name to the base
URL). Hashes and sizes are the manifest's.

| File | Size (bytes) | SHA-256 | Sets | May ship (manifest `ship`) |
|---|---:|---|---|---|
| `mel_spectrogram.onnx` | 270,742 | `fdd59e65c515331308e4c8841edf99972deca646bdf6197744c2a5b7755e3de9` | small, full | yes |
| `beat_this_small.onnx` | 10,555,592 | `a5f8d39d989f31859454ba27afe61c5317ca95e4d9373e6853e5361b8937172f` | small | counsel |
| `beat_this.onnx` | 83,162,650 | `5f810debe53459b559127fb55bbad40035bb47cc567b20e501670f968c770f02` | full | counsel |
| `licenses/beat-this-rs-MIT.txt` | | (copy from `models/licenses/`) | | |
| `licenses/beat_this-MIT.txt` | | (copy from `models/licenses/`) | | |

The licence texts must sit beside the files: both are MIT, and MIT asks that its copyright and
permission notice be included with all copies. `models/licenses/` holds them, read at their
sources on 2026-12-03 (the `beat-this-rs` text at commit 1ae768e, the CPJKU text at commit
b95c8ab); `license_files` in the manifest names which go with which model.

To fill the folder from a checkout that has fetched everything:

```bash
scripts/fetch-models --check                    # all three files present and verified
mkdir -p mirror/licenses
cp models/*.onnx mirror/
cp models/licenses/*.txt mirror/licenses/
shasum -a 256 mirror/*.onnx                     # compare with the table above
```

Then upload `mirror/` to the host, and check from another machine:

```bash
DJ_MODELS_BASE_URL=<the base URL> scripts/fetch-models --dir /tmp/mirror-check
```

## Before uploading the "counsel" files

`beat_this_small.onnx` and `beat_this.onnx` are marked `ship = "counsel"`: their code and weights
are MIT, but the upstream note says some training files are copyrighted or under limited
Creative Commons licences (`docs/release/questions-for-counsel.md`, question 1). A public mirror
redistributes them. Whether to host them publicly, privately (for the owner's builds only), or
not at all is part of that question. Without them the product uses the DSP beat tracker; what
that costs is recorded under RL-02 in `docs/acceptance/m10.md`.

## Records prepared for models not yet in the manifest

These have no file in the manifest yet (the tickets that use them add the entries). Their
provenance, read at the sources on 2026-12-03, so the entries start complete:

| Model | Code licence | Weights licence and statement | Training data | Ship |
|---|---|---|---|---|
| `htdemucs` (ST-02, personal build) | MIT ("Demucs is released under the MIT license", `https://github.com/facebookresearch/demucs`) | Not MIT: "The model weights are not covered by the MIT license, and are provided only for scientific purposes" (author, `https://github.com/facebookresearch/demucs/issues/327`) | "Trained on MusDB + 800 songs" (README). MUSDB's maintainer says its restrictions cover commercial inference with a pretrained model (`https://github.com/sigsep/sigsep-mus-db/issues/87`) | no |
| SCNet (ST-02 trial) | MIT (stated in the issue below) | "distributed under the MIT License, consistent with the source code"; redistribution including ONNX exports allowed (maintainer, 2026-07-17, `https://github.com/starrytong/SCNet/issues/35`) | MUSDB18(-HQ), as a commenter quotes the README (not read at the README); questions on commercial use in that issue have no maintainer reply | no (MUSDB, as above) |
| Whisper (AN-07 spike) | MIT, "Copyright (c) 2022 OpenAI" (`https://github.com/openai/whisper/blob/main/LICENSE`) | Same licence file (the repository states no separate weights licence) | "680,000 hours of audio and the corresponding transcripts collected from the internet" (`https://github.com/openai/whisper/blob/main/model-card.md`) | counsel (questions-for-counsel.md, questions 5 and 10) |

The `weights_license` field takes an SPDX identifier that is on the allow list; research-only
weights such as `htdemucs` have none. They are recorded in `models/MANIFEST.research.toml`
with a `LicenseRef-` weights licence, `ship = "no"` and `sets = ["research"]`, compiled in only
with the `research-models` feature (ADR 0024). `scripts/fetch-models --set research` ignores
`DJ_MODELS_BASE_URL`: those files never go on the mirror.

## When an entry is added

A new model (a splitter in ST-02, Whisper in AN-07, the sellable build's analysis in ST-06)
needs the full provenance record in the manifest (`dj-analysis`'s manifest tests require every
field), its licence texts in `models/licenses/`, and a row in the table above. Research-only
weights get `ship = "no"` and never go on the mirror.
