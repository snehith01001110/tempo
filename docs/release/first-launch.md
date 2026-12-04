# First launch: the matrix to run once signing exists

For the owner, after `scripts/release` has made a signed, notarized and stapled disk image
(RL-07, ADR 0040). Nothing here can be tested before then: an ad-hoc build is trusted only by
the Mac that built it, and Gatekeeper and the privacy prompts behave differently for it.

Use a Mac (or a fresh user account) that has never run the app, with no development tools
needed. Copy the disk image there the way a buyer gets it: **downloaded with a browser** from a
web server (so it carries the quarantine flag), not copied from the build Mac by AirDrop or a
shared folder. Check the flag with `xattr -l <dmg>` (`com.apple.quarantine` must be listed).

Before each row: quit the app, and (for a clean first run) remove its state with
`rm -rf ~/Library/Application\ Support/dj` **on the test Mac only**, and reset its privacy
choices with `tccutil reset All <bundle id>`.

## The matrix

| # | How it is opened | Music in | What should happen |
|---|---|---|---|
| 1 | Double-click the downloaded `.dmg`, drag the app to Applications, open it from Applications | — | The disk image mounts without a warning. The first open says the app was downloaded from the internet and asks to open it ("Open"), naming the developer; no "cannot be checked for malicious software" and no "damaged" message. The window shows "Starting…", then the console. |
| 2 | Open the app straight from the mounted disk image, without copying it | — | It opens the same way (macOS runs it from a randomized read-only location, "App Translocation"). The console works; quitting leaves no `dj-engine` in Activity Monitor. |
| 3 | From Applications | `~/Music/<folder>` | "Choose music" opens the native panel in Music; choosing the folder plays it. No privacy prompt (Music is not a protected folder). |
| 4 | From Applications | `~/Documents/<folder>` | Choosing it in the panel plays it with **no** prompt: a folder chosen in the open panel is the person's own choice. If macOS asks "would like to access files in your Documents folder", note which process it names (the app, or `dj-engine`) and whether the set then plays; that is a finding for ADR 0040. |
| 5 | From Applications | `~/Desktop/<folder>` and `~/Downloads/<folder>` | As 4. |
| 6 | From Applications | A folder on an external drive (USB or Thunderbolt) | As 4 (the prompt, if any, is "files on a removable volume"). Unplugging the drive while a set plays: the music must not stop mid-track; note what the console shows for tracks that can no longer be read and what plays next. |
| 7 | From Applications | A folder on a network share (SMB), mounted in Finder | As 4 (the prompt, if any, is "files on a network volume"). Analysis is slower; playback does not stutter on a wired network. Note what happens on Wi-Fi. |
| 8 | From Applications, a second time | The folder from 3 | Nothing is analysed again (the cache is used); the console asks for music again (it does not reuse the last folder unless the set is resumed). |
| 9 | From Applications, with a library made earlier by the command line in `~/Library/Application Support/dj` | Its folder | The app uses it: no analysis again, ratings and the set log are there. |
| 10 | Help > Licences; About | — | The notices open; About shows the version, build number and commit, and no "personal build" line. |
| 11 | App menu > Check for Updates… | — | Greyed out in a build made without `DJ_UPDATE_FEED_URL` and `DJ_UPDATE_PUBLIC_KEY`. With them: see `docs/release/updates.md`. |
| 12 | Force-quit the app (Activity Monitor or ⌥⌘⎋) while a set plays | — | The music stops within a second; no `dj-engine` is left in Activity Monitor. Opening the app again and pressing Resume continues the set. |
| 13 | End `dj-engine` in Activity Monitor while a set plays | — | The window says the music engine stopped, with its last log lines, Restart and Quit. Restart continues the set. |

## What to record

For each row: pass or what happened instead, the macOS version, and any prompt's exact wording
and the process it names. Faults go into `docs/backlog.md`; anything about privacy prompts goes
into ADR 0040 as an amendment.

## Checks the owner can run on the signed disk image

```sh
spctl --assess --type open --context context:primary-signature -vv <dmg>   # accepted, "Notarized Developer ID"
xcrun stapler validate <dmg>                                                # "The validate action worked!"
codesign --verify --strict --deep -vv /Applications/<name>.app              # valid on disk, satisfies its requirement
codesign -d --entitlements - /Applications/<name>.app                       # no entitlements
```
