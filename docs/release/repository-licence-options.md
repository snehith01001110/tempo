# The repository's licence and visibility: options

> **DRAFT for review by a lawyer; not legal advice; not in force.**
> Written 2026-12-03 by a coding agent for the owner and counsel (M10, RL-09). It describes the
> paths the owner is choosing between and what each means for a product sold later. **It
> recommends nothing.** No licence file has been added and the repository's visibility has not
> been changed; both are the owner's decision (`docs/m10/plan.md` section 8). Licence
> descriptions below were read at their source on 2026-12-03 unless marked (unverified); counsel
> reads the full texts.

## Where things stand

- The repository is **public** on GitHub, created 2026-12-01, with **no licence file**, no forks
  and no stars as of 2026-12-03 (GitHub API). Its whole history is public.
- Every crate's `Cargo.toml` says `license = "LicenseRef-Proprietary"`, with no file that
  defines it. `publish = false`, so nothing is on crates.io.
- **No licence means no permission.** choosealicense.com, run by GitHub (read at the source,
  `https://choosealicense.com/no-permission/`): "When you make a creative work (which includes
  code), the work is under exclusive copyright by default", and without a licence "nobody else
  can copy, distribute, or modify your work".
- **What the public repository already grants.** GitHub's Terms of Service, section D.5 (read
  at the source): "By setting your repositories to be viewed publicly, you agree to allow others
  to view and 'fork' your repositories". choosealicense.com adds that this grants no broader
  permission to use the code.
- **Who wrote it.** 137 of 138 commits carry an AI co-author line. Whether that affects who
  owns what, and so what the owner can license, is question 6 in `questions-for-counsel.md`;
  it bears on every path below.
- **Third-party code** in the product keeps its own licence whatever is chosen here
  (`THIRD-PARTY-NOTICES`, RL-03). The MPL-2.0 crates (symphonia) require their source to stay
  available under MPL-2.0 if modified, on every path.

## Path A: public, under a licence that reserves commercial rights ("source available")

The source stays readable; others may use it only as the licence allows, and selling it stays
the owner's.

Examples to read at their source:
- **PolyForm Noncommercial 1.0.0** (`https://polyformproject.org/licenses/noncommercial/1.0.0`):
  permits use, copying, distribution and modification for noncommercial purposes ("Any
  noncommercial purpose is a permitted purpose"); commercial use is not granted.
- **Business Source License 1.1** (`https://mariadb.com/bsl11/`): permits copying, modifying
  and "non-production use"; the licensor may add an "Additional Use Grant"; each version
  converts to a named open-source "Change License" (GPL 2.0 or later, or compatible) on its
  Change Date or the fourth anniversary of its first public distribution, whichever is first.
  It states that it "is not an Open Source license".

What it means for a product sold later: buyers pay for the built, signed app and the licence
file; anyone can read the code, and the licence decides whether a hobbyist may build it for
themselves. Contributions from others would need an agreement if the owner wants to keep
selling them. The licence check (RL-08) is visible in the source, which is normal for
source-available products; it deters, it does not prevent.

To do on this path: choose the licence; add it as `LICENSE`; set `license` in `Cargo.toml` to
its SPDX identifier (for example `PolyForm-Noncommercial-1.0.0` or `BUSL-1.1`), which
`cargo deny` and the notices generator (RL-03) read; state it in the README.

## Path B: public, under an open-source licence

Anyone may use, change and redistribute the code, including commercially, within the
licence's terms.

- A **permissive** licence (for example MIT or Apache-2.0) lets anyone build and sell their
  own copy. The owner can still sell the signed app, support and updates, but the code is not
  scarce.
- A **copyleft** licence (for example GPL-3.0 or AGPL-3.0) requires distributors of changed
  versions to share their source under the same licence. The owner, as copyright holder, can
  still sell the same code under other terms ("dual licensing"), but only for code the owner
  holds the rights to, which makes question 6 and contributor agreements central.
  (General description of these licence families; their texts were not reviewed for this
  draft.)

What it means for a product sold later: the licence file (RL-08) can be removed by anyone who
builds from source, legally. Revenue relies on convenience, signing, support and the name
(trade marks are not licensed by a copyright licence; question 11).

To do on this path: as in path A, with the chosen open-source licence; check that every
dependency's licence is compatible with it (`deny.toml` today allows permissive licences and
MPL-2.0, ADR 0002).

## Path C: make the repository private

The code stops being readable to others from now on.

- **What it does not undo.** The history has been public since 2026-12-01. Copies made before
  the change stay with whoever made them. GitHub's documentation (read at the source,
  `https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/setting-repository-visibility`):
  "GitHub will detach public forks of the public repository and put them into a new network",
  "Public forks are not made private", and "Stars and watchers for this repository will be
  erased". There are no forks today.
- Without a licence those copies carry no permission beyond viewing and forking on GitHub
  (above), so the position of anyone who copied it is the same as today.
- CI minutes, GitHub Pages and other features may differ for private repositories on the
  owner's plan (unverified; check the plan).

What it means for a product sold later: the simplest position for a closed commercial
product. A licence file in a private repository is optional; `Cargo.toml` can keep
`LicenseRef-Proprietary`, ideally with a short file defining it.

To do on this path: change visibility in the repository settings (the owner only); decide
whether to add a proprietary notice file; check that nothing in CI depends on the repository
being public.

## Combinations

The paths combine: for example private now and public later under path A or B, or a public
mirror of selected parts. A licence once granted for a published version cannot be taken back
from those who received it under it (general principle; counsel confirms), so the order is
"private or unlicensed first, licence later" if the owner is unsure.
