# Updates: built in, switched off

The app carries Sparkle 2 (RL-07, ADR 0040; MIT, listed in `THIRD-PARTY-NOTICES`). Every build
made without the two settings below has an empty feed address and an empty public key in its
`Info.plist`: the updater is not started, nothing is fetched, and Check for Updates is greyed
out. Automatic checks are off in every build (`SUEnableAutomaticChecks`); a configured build
checks only when the person chooses Check for Updates.

## What the owner does to switch them on

None of this is done by the scripts; it needs the owner's keys and hosting (`docs/m10/plan.md`
section 8).

1. **Make the feed's signing key, offline, once.** Fetch Sparkle (`scripts/fetch-sparkle`,
   or download the same release from its project page) and run its `bin/generate_keys` from
   the full archive. It keeps the private key in the owner's login keychain and prints the
   public key (base64). Export a backup of the private key (`generate_keys -x <file>`) to
   offline storage. The private key never goes into this repository, a build or a server;
   `crates/dj-cli/tests/no_secrets.rs` fails if a key file or a private-key header is committed.
2. **Choose the feed's address**, an `https://` URL on the owner's site, such as
   `https://example.com/<name>/appcast.xml`.
3. **Build the release with both:**
   ```sh
   DJ_UPDATE_FEED_URL=https://example.com/<name>/appcast.xml \
   DJ_UPDATE_PUBLIC_KEY=<base64 public key> \
   DJ_SIGN_IDENTITY="Developer ID Application: …" DJ_NOTARY_PROFILE=<profile> \
   scripts/release
   ```
   The build number (`CFBundleVersion`, what Sparkle compares) is the number of commits on
   `HEAD` unless `DJ_BUILD_NUMBER` says otherwise; it must grow with every release.
4. **Publish each release:** sign the notarized disk image with
   `bin/sign_update <dmg>` (it reads the key from the keychain and prints
   `sparkle:edSignature` and `length`), and add an item to the appcast with the version, the
   minimum macOS (26.0) and the enclosure. Sparkle's `bin/generate_appcast <folder>` writes the
   whole appcast from a folder of releases. Upload the disk image and the appcast.
5. **The first build with updates on must be installed by hand**; from then on each build
   finds the next.

A build's feed and key are fixed in its bundle: changing the key later means shipping one build
signed with both (see Sparkle's documentation on key rotation) before dropping the old one.

## How it is tested

`scripts/update-check` builds two test apps (build 1 and build 2, a separate bundle identifier),
makes a throwaway key pair for the run (`app/test/ed25519.swift`, CryptoKit) and deletes it
after, serves an appcast from `target/update-check/feed` over HTTP on 127.0.0.1, and starts
build 1 with `DJ_APP_TEST_UPDATE=1`, which checks at once, downloads without asking, quits so
that Sparkle installs, and does not relaunch. It passes when an archive with a wrong signature
is refused and build 1's bundle then becomes build 2 from the correctly signed one, with a valid
code signature and no process left. Build 1 runs from a temporary folder outside `~/Documents`
(Sparkle's installer may not touch a protected folder without asking the person); its state
directory stays under `target/`.

Ad-hoc test builds are signed with the requirement `designated => identifier "<bundle id>"`:
Sparkle installs an update only when the new app satisfies the old one's requirement, and an
ad-hoc signature's own requirement is its hash, different in every build. Developer ID builds
keep Apple's requirement.
