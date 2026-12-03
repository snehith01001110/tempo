# ADR 0040: The app bundle, updates and the licence file

Status: Accepted (2026-12-03) for the licence file (RL-08). The app bundle (RL-06) and signing,
notarization and updates (RL-07) are being built in another lane at the same time; their
decisions are added here as sections of their own.

## Context

The owner wants to be able to sell the app one day, by direct download from their own website
with a licence key, with everything prepared and switched off until wanted
(`docs/m10/5-release.md`). Payment, keys and hosting are the owner's (`docs/m10/plan.md`
section 8); nothing here needs an account, and no real key is made.

## The licence file (RL-08)

**Built and switched off.** The check lives in its own crate, `dj-licence`, which the `dj`
binary compiles in only with its `licence-check` feature. No build enables it by default; with
it off the app is fully unlocked, shows nothing about licences, and carries none of the code
(`crates/dj-cli/tests/sellable_build.rs` reads the default build's dependency tree and the built
binary for it). The owner switches it on for the sellable build once they have keys
(`docs/release/licensing.md`).

**The format.** A text file between `-----BEGIN DJ LICENCE v1-----` and
`-----END DJ LICENCE-----`: product, licensee, major version, issue date, an optional expiry
(the last valid day) and an id, one `name: value` line each, then the Ed25519 signature in hex.
The signed bytes are the header and the fields re-serialised in a fixed order, so line endings
and spacing changed in transit (email) do not break a licence, while any change to a field
does. Unknown or repeated fields are refused. Ed25519 (`ed25519-dalek` 3, BSD-3-Clause, strict
verification) is small, fast, and needs no certificate machinery.

**Verification is offline**, against two public keys embedded in the build (a current one and a
spare, so the signing key can be rotated without invalidating licences sold), for this product
(`dj_core::PRODUCT_NAME`) and this major version. No phoning home and no machine binding: a
licence is for a person. A leaked or refunded licence is revoked by its id in a list shipped
with the next update. The embedded keys are empty placeholders: nothing verifies until the owner
replaces them with keys made offline. No private key exists in the repository; tests make
throwaway key pairs from fixed seeds, labelled test-only.

**The trial** is 14 days from the first run, kept in the state directory (`trial.json`: the
first run and the latest time seen). The time used is the latest time seen less the first run,
so a clock set back never gives days back. Deleting the file starts a new trial: the trial is a
courtesy, not protection, and a disk error never locks the app (an unreadable trial counts from
now).

**What a missing licence does** (with the check on, after the trial): the set playing finishes;
a new set does not start (choosing a folder, play and resume are refused with the reason, and a
set whose first tracks become ready is not started, before the old one would be stopped).
Nothing is deleted, encrypted or hidden. Audio first: the check never runs on the audio path
and never interrupts what is playing.

**The signer** is a separate binary, `dj-licence-sign` (`crates/dj-licence-sign`): it prints
the public key of a private key file (a 32-byte seed in hex) and signs licences. It is never
part of the app or the bundle.

## Consequences

- `ed25519-dalek` 3 and its dependencies (`curve25519-dalek`, `ed25519`, `signature`,
  `subtle`, `zeroize`, `fiat-crypto`; BSD-3-Clause, MIT/Apache-2.0) are in the workspace but
  not in the default `dj` binary; `cargo deny check` passes. The third-party notices are generated for
  the default build and so do not list them; a build with the check on needs its notices made
  with the feature (to be handled with RL-11's release dry run).
- Switching the check on is a build flag (`--features licence-check`) plus the owner's two
  public keys in `dj_licence::PUBLIC_KEYS`; `docs/release/licensing.md` gives the steps and how a
  purchase becomes a file.
- The app (RL-06) still needs a way to put a licence file into the state directory, and a place
  to show the trial's days left; neither is built while the check is off.
