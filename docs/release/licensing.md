# Licensing: from a purchase to a licence file

Written 2026-12-03 for the owner (M10, RL-08; ADR 0040). Not legal advice. Everything here is
built and **switched off**: no build checks a licence until the owner switches the check on, and
no real key exists anywhere.

## What exists

- **The licence file** (`crates/dj-licence`): a small text file the buyer keeps.

  ```
  -----BEGIN DJ LICENCE v1-----
  product: dj
  licensee: A Buyer <buyer@example.com>
  major: 1
  issued: 2026-12-03
  expires: 2027-12-03          (optional; most licences leave it out)
  id: ORDER-12345
  signature: 3f9c…(128 hex characters)
  -----END DJ LICENCE-----
  ```

  The signature is Ed25519 over the header and the fields in that order. It is verified offline
  against two public keys built into the app (a current one and a spare), so the owner can move
  to the spare key without breaking licences already sold. No phoning home, no machine binding:
  the licence is for a person. Line endings and spacing may change on the way (email); the
  fields may not.
- **Revocation**: a leaked or refunded licence's id goes into `dj_licence::REVOKED`, shipped in
  the next update.
- **The trial**: 14 days (`dj_licence::TRIAL_DAYS`) from the first run, kept in the state
  directory (`trial.json`). A clock set back never gives days back. Deleting the file starts a
  new trial: the trial is a courtesy, not protection.
- **What happens without a licence after the trial**: the set that is playing finishes; a new
  set does not start, and the console says why. Nothing is deleted or locked away: the
  library, ratings and sets stay.
- **The signer** (`crates/dj-licence-sign`, binary `dj-licence-sign`): the owner's tool, never
  part of the app or the bundle.

  ```
  dj-licence-sign public-key --key <private key file>
  dj-licence-sign sign --key <private key file> --licensee "A Buyer <buyer@example.com>" \
      --major 1 --issued 2026-12-03 --id ORDER-12345 [--expires 2027-12-03] [--out licence.txt]
  ```

- **Where the app reads it**: `licence.txt` in the state directory (`~/Library/Application
  Support/dj`). The buyer adds it with the app's menu, *Add Licence File…*, or with *Add a
  licence file…* in the console's Health sheet: the engine verifies it and stores it only if it
  verifies (`POST /v1/licence`, `docs/api.md`). About and Health show who it is licensed to, or
  the trial's days left. With the check off none of this appears.

## What the owner has to do, in order

1. **Make the keys, offline.** On a machine you trust, outside every repository:
   `openssl rand -hex 32 > licence-key-current` and the same for `licence-key-spare`. Each file
   is a private key: keep both safe (a password manager, and an offline copy). Anyone who has
   one can make licences.
2. **Put the public keys in the app.** `dj-licence-sign public-key --key licence-key-current`
   prints 64 hex characters; put it, and the spare's, in `dj_licence::PUBLIC_KEYS`
   (`crates/dj-licence/src/lib.rs`), replacing the empty placeholders. Public keys are not
   secret.
3. **Choose how a purchase becomes a file** (below).
4. **Switch the check on** for the sellable build: `scripts/release --licence-check` (it passes
   `--licence-check` to `scripts/app`, which builds the engine with the `licence-check` feature
   and shows the licence in the app). It is refused while the keys are the placeholders. To try
   the app with the check on before that, `scripts/app --licence-check` builds it anyway and says
   that nothing will verify. Without the feature the check is not compiled in at all
   (`crates/dj-cli/tests/sellable_build.rs` proves the default build carries none of it). The
   third-party notices already list the signature crates (BSD-3-Clause, MIT/Apache-2.0), marked
   as being in that build only. `scripts/release-check --licence-check` then expects the check on
   (the dry run, RL-11, checks the default: off).
5. Decide the trial's length, and whether licences expire (most desktop apps' do not; an
   expiry here ends the licence, not just updates).

## How a purchase turns into a licence file

Two shapes; both need the owner to choose a payment provider (`docs/release/terms-of-sale-notes.md`).

- **A webhook and one small function.** The payment provider (a merchant of record such as
  Lemon Squeezy, Paddle or Stripe's managed payments; fees and terms unverified) calls a URL
  when an order is paid. A small function (a serverless function, or a tiny server) checks the
  provider's signature on the call, runs the signer's logic with the private key from the
  host's secret store, and emails the licence file, or shows it on the order page. The key then
  lives on that host: it must be kept as a secret there and nowhere else. The function is about
  thirty lines around `Licence::signed_bytes` and an Ed25519 signature; it is not written,
  because the host and provider are the owner's choice.
- **A hosted key service.** Some providers issue licence keys themselves (Polar, Keygen,
  Lemon Squeezy's licence keys). Those are their keys, not this format: the app would then have
  to ask their server, or verify their signed format, which changes `dj-licence`. Simpler to
  keep this format and use the webhook.
- **By hand, at first.** For the first sales the owner can run `dj-licence-sign sign` and send
  the file. Nothing in the app changes later.

## What this deliberately does not do

- It does not stop a determined person: anyone can patch a binary. It keeps honest people
  honest and makes the terms visible.
- It never deletes, encrypts or hides the user's library, ratings or sets, and never stops a
  set that is playing.
- It does not contact any server.
