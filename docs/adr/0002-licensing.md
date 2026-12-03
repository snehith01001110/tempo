# ADR 0002: Licensing policy and enforcement

Status: Accepted (2026-11-30); amended by 0024 (research-only weights and the two builds)

## Context

The product may ship closed-source and commercially. Only permissive licenses (and MPL-2.0,
whose file-level copyleft is compatible with closed distribution of our own code) are allowed.
cargo-deny can enforce this for Rust crates only. It cannot see bundled C/C++ sources, model
weights, or the terms of the data a model was trained on.

## Decision

Allowed licenses: MIT, Apache-2.0, BSD-1-Clause, BSD-2-Clause, BSD-3-Clause, ISC, Zlib,
Unicode-3.0, Unicode-DFS-2016, MPL-2.0. A dependency licensed under an `OR` expression is
acceptable if one alternative is allowed.

Enforcement:

- `deny.toml` holds the allowlist. CI runs `cargo deny check` (licenses, bans, advisories,
  sources) on every push.
- `licenses.include-dev = true`: since cargo-deny PR #557 dev-dependency licenses are skipped
  by default. We check them anyway.
- `graph.targets = ["aarch64-apple-darwin"]` (the only shipping platform) and
  `all-features = true`, so feature-gated dependencies are audited.
- Only crates.io is an allowed source. `ort` is banned (ADR 0003).
- Model weights need an entry in `models/MANIFEST.toml`, with the weights' license (not just
  the code's) and a training-data note. A test checks each model license against `deny.toml`.
- Bundled native code is reviewed by hand: Signalsmith Stretch and Signalsmith Linear (MIT, via
  signalsmith-stretch) and SQLite (public domain, via rusqlite's bundled feature).

Excluded components and why:

| Component | Reason |
|---|---|
| Essentia | AGPL |
| libKeyFinder | GPL-3.0 |
| aubio | GPL |
| Rubber Band | GPL unless a commercial license is bought |
| madmom models | CC BY-NC-SA |
| allin1 | depends on madmom and Demucs |
| S-KEY weights (`skey.pt`) | non-commercial research only (ADR 0004) |
| Research-only weights (HTDemucs, SCNet and any other trained on restricted data) | banned from anything distributable; allowed only behind the `research-models` feature in the personal build, listed in `models/MANIFEST.research.toml` (ADR 0024) |
| libfdk-aac (symphonia adapter) | Fraunhofer FDK AAC license, not on the allowlist |

Developer tools used offline are not dependencies and may carry other licenses, as long as
they are not linked into or shipped with the product. Today: LAME (LGPL) produces the committed
MP3 fixtures from our own synthetic audio, and FFmpeg is used only for manual verification.

## Consequences

- Adding a crate means running `cargo deny check` locally first; CI rejects violations.
- Permissive licenses still require attribution in distributed binaries, and MPL-2.0 requires
  that the source of MPL files (symphonia, unmodified) be available. Generating a third-party
  notices file at release time is on the backlog.
- The Beat This! weights are MIT, but upstream notes that some training files are fully
  copyrighted or under limited Creative Commons licenses and leaves the assessment to the user.
  This is recorded in the manifest; a legal review before commercial release should look at it.
