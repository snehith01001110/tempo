# Music sources other than files: a note

Status: a note for the owner, 2026-12-03 (M10, RL-10). Not a design and not a plan: the owner
decided that music comes from files only and the code stays neutral about the source
(`docs/m10/plan.md` section 1). This records what a streaming source would touch, what it
would need from a provider, and which kinds of service run DJ integrations, so the door can be
opened later without rediscovering it. File references are to the code at 979b4f1.

Not legal advice: whether a given use of a service's audio is allowed is a matter for that
service's contract and for counsel.

## What assumes local files today

| Where | What it assumes | Behind a trait already? |
|---|---|---|
| `dj_core::decode::Decoder` (`crates/dj-core/src/decode.rs`) | Audio is a file at a `&Path`; `decode` returns the whole song in memory; `read_tags` reads the file's tags | Yes, a trait, but its methods take a path. A source that is not a file needs either a local cache file (no change) or a second method taking a reader or a source id |
| Library scan (`dj_library::Library::scan`, `crates/dj-library/src/lib.rs`) | Songs are found by walking a folder (`read_dir`) and filtering by extension; `(path, size, mtime)` is the fast path | No. A source would add a second way to list songs, beside the folder walk |
| Identity (ADR 0011) | A track is the BLAKE3 hash of its file's bytes (`TrackId`); the analysis cache is keyed by that hash, the analyzer version, the config fingerprint and the decoder id | No, but it needs none: any source that can deliver the exact same bytes, or a stable id plus a version, can produce a `TrackId`. A stream whose bytes differ by session (watermarking, per-session encryption) would need an identity from the provider's id instead |
| Analysis ahead of play (ADRs 0016, 0021) | Every song is decoded and analysed before a set starts (PF-03 starts on the first songs and takes the rest in as they arrive); the planner needs beats, key, sections and the mix map of every candidate | Not a trait question: a source must let the whole song be decoded ahead of time, on the Mac, before it is chosen |
| Playback (`dj_engine::media::TrackBuffer::load`, `crates/dj-engine/src/media.rs`) | A song is decoded from its path when it is loaded onto a deck (PF-04 makes this a window) | Goes through the `Decoder` trait, so it follows whatever the decoder does |
| Stems (`dj_core::stems::StemStore`, `crates/dj-core/src/stems.rs`; `FsStemStore` in `crates/dj-library/src/stems.rs`) | Separated stems are stored on disk, keyed by `TrackId` and separator | Yes. Source-neutral already; whether a provider allows storing derived audio is the question |
| Artwork (`dj_analysis::decode::artwork`) | Read from the file's tags or an image in its folder | No; a provider's artwork would be a second source |
| The console's folder picker (`crates/dj-server/src/folder.rs`, ADR 0021) | The music is a folder on the engine's Mac | No; a source would add a second chooser |

**At no cost today.** `Decoder` and `StemStore` are already traits keyed by things a source
could supply (a path to a cached file; a `TrackId`). Nothing else can take a source behind a
trait without new code, so nothing is changed in this ticket (the ticket allows renames only,
and none would help).

## What a streaming source would need from a provider

1. **Decoded audio ahead of time, on the device.** The planner analyses every candidate before
   choosing it, and audition (TX-04) renders a transition before it plays. Streaming the
   current song only, as a player does, is not enough: the whole catalogue in a crate or
   playlist must be available for analysis, ahead of the set.
2. **Permission to analyse** (beats, key, loudness, structure) **and to keep the analysis**,
   keyed by the provider's track id, between sessions.
3. **Permission to mix**: time-stretch, pitch-shift, EQ, filter, loop and overlap two or more
   songs.
4. **Permission to separate stems**, and to store them, if stem techniques are to work on that
   source (trade press reports that one large service's DJ integration does not offer stems;
   see below).
5. **Offline behaviour**: what happens if the connection drops mid-set. Audio first (AGENTS.md)
   means the next songs must already be on the Mac.
6. **A stable track identity** and versioning, so an analysis stays tied to the audio it came
   from (ADR 0011's rule).
7. **Terms for public performance**: whether the service's licence covers playing in a venue
   at all (often it does not; the performance licence is the venue's or the DJ's).

## Which kinds of service run DJ integrations

All from trade press found on 2026-12-03, not read at the providers' own partner pages
(unverified):

- **DJ-focused download stores with a streaming tier.** Beatport LINK and Beatsource LINK
  stream into rekordbox, Serato DJ, Traktor, VirtualDJ, djay and Denon's Engine hardware
  (announcements 2019 to 2021). Beatsource is described as an open-format catalogue, which
  matches this product's open-format sets.
- **Large general streaming services.** "DJ with Apple Music" (announced 2025-03-25) lists
  djay, rekordbox, Serato, Engine DJ, Denon DJ, Numark and RANE DJ; reports say stems are not
  supported through it. Other general services (TIDAL, SoundCloud) have offered DJ integrations
  in some periods; current status not checked.
- **Record pools** for working DJs (downloads, sometimes with an app): files, so they already
  work with this product as it is.

No public developer programme or SDK for any of these was found; integrations appear to be
partnerships negotiated with each DJ-software maker. Approaching one is the owner's to do
(`plan.md` section 8).

## If it is ever done

The smallest change that keeps the code neutral: a `Source` trait beside the folder walk that
lists songs with a stable id and delivers each as a local cache file the `Decoder` can read.
Identity, analysis, the planner, the engine and stems would then be unchanged. Licensing,
caching limits and offline rules would live in that one implementation. This would need an
ADR when it is real.
