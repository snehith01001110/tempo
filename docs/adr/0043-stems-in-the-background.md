# ADR 0043: Stems in the background

Status: Accepted (2026-12-03). Extends ADR 0024 (separators and the two builds) and ADR 0037
(one heavy job at a time); amends ADR 0017 (stem playback) and ADR 0028 (track visuals).

## Context

ST-02 runs `htdemucs` on rten (about 40 s and 1 GB for a 4-minute song on the development Mac)
and ST-03 stores three stems a song as FLAC. Nothing ran a separator inside the live process,
`has_stems` was hard-coded false, and the analysis had nothing measured from stems. ST-04 asks
for separation as a background job under the PF-07 scheduler that a set never waits for, a
stems layer in the analysis keyed by the separator, stem waveforms for the screen, and an
end-to-end test with fixture stems in place of a separator.

## Decision

**One job per folder, under the scheduler.** The live process (`dj serve`, `dj play`) starts a
separation job when a folder's set starts (`crates/dj-cli/src/stems.rs`). It registers with the
scheduler as `JobKind::Separation` only while it has work, after audition, measuring and
analysis in right of way. Order: the tracks of the current plan, then the shortlists, then the
rest of the folder in path order. It asks at every segment of the separator's work
(`htdemucs`: 7.8 s of audio, a few seconds of compute) whether it may go on, so audition, an
underrun or memory pressure holds it within seconds. With nothing playing (`dj serve` stopped)
it keeps working through the folder. When it runs out of work it leaves the scheduler and drops
the model.

**A crash loses one song.** The store writes `entry.json` last (ADR 0024), so a song stopped
mid-way has no entry and is separated again from its start. Resuming inside a song was not
built: it would need the overlap-add state saved per segment, for at most 40 s of work.

**Arrival is an input.** When a song's stems, layer and waveforms are stored, the job tells the
live set, which sends the session `CommandKind::StemsReady([ids])` (caller `stems`); the command
goes to `commands.jsonl` like any command. The session marks the tracks in the planner
(`Planner::set_stems`) and replans what is not committed; a committed transition never changes
under the engine. Replaying the log at the same output times gives the same set (a test). Stems
evicted by the cap (below) leave the same way, `CommandKind::StemsGone`. At a set's start,
tracks whose stems and layer are already stored have them from the first plan.

**The stems layer** (`dj_core::stems::StemLayer`, table `stem_layers`): per stem (the four,
`other` derived as always), K-weighted loudness on each beat of the grid (the mix map's band
convention: a beat spans from 10 ms before its grid time) and a body level (the 90th percentile
of its beat levels). Keyed by track and separator id, with `STEM_LAYER_VERSION` and a digest of
the beats it was measured on: a layer of another version or measured on another grid is
measured again from the stored stems, without separating. The beat analysis and its cache key
are untouched (ADR 0024's amendment of 0006). AN-03 and AN-05 add their products here.

**Stem waveforms** (ADR 0028): four lanes (drums, bass, vocals, other) with the mix waveform's
points (`frames_per_point` frames at the engine rate, the peak of each stem's mid signal),
stored under `<waveform key>:stems:<separator id>` and served at
`GET /v1/tracks/{id}/stems/waveform` (same byte layout; `?v=<key>` cached for good). A track's
detail says `stems: true` and gives `stem_waveform` once its stems are ready.

**The status** (`library.stems`): the separator's id or why there is none, tracks ready and in
all, the track being separated, the store's size on disk, and whether the store is at its cap.

**The cap** (`library.stems.cache_gb`, ST-03) is enforced after every song. Entries of the
current plan are never deleted. Once the store is at its cap, the job separates only the plan
and the shortlists, so a folder larger than the cap does not make it delete and remake the
same songs in a loop.

**Which separator.** `analysis.stems.separator`: `htdemucs` (the default; runs only in the
personal build with `analysis.stems.allow_research_models`), `folder`, or `none`. In the
sellable build the default therefore means no stems, and the status says why. `folder` (id
`folder:1`) reads stems another program made, `<folder>/<file name without extension>/
{vocals,drums,bass}.wav` at the file's rate: it is how the end-to-end test injects each
fixture's exact stems in place of a separator, and it lets an owner use stems made elsewhere.
It contains no model, so it is in every build. The store lives beside the library database
(`<db folder>/stems`).

**Playing them, until ST-05.** A track whose clips in the timeline have stem lanes is loaded
with its stems: the file is decoded once, the mix resampled for the engine and the four stems
loaded from the store and resampled. A timeline waits for those stems as it waits for its
tracks (the engine keeps playing the timeline it has). Stems that cannot be read are not asked
for again in that set; the deck plays the mix and ignores its stem lanes (ADR 0017). Whole stems
take four times a track's buffer: acceptable only because stems exist in the personal build
alone today. ST-05 replaces this with windows inside the 500 MB stem budget.

**Activity, at a set's start (AN-03).** An activity source gives, per beat, how active each
stem is, with its id and grade: the stems layer (each stem's level against its own body
level), Apple's analysis (ST-06, not built), or our own split, which today is the mix map's low
band (bass only; no vocals, no drums). The layer (version 2) also keeps each beat's sounding
share, the part of the beat whose 10 ms windows are within 20 dB of the stem's body, less how
far the whole mix has fallen there: a held note's release keeps a breath's mean level up, and
a fade lowers the voice with the mix. Vocal lines are runs of beats whose vocal share reaches
one half. When a set starts, each track's analysis takes what its source knows: sections'
`vocal_activity` and `has_beat`, and mix points' `vocal` (just ended, starts within, inside a
line). This is not written into the stored analysis (the beat analysis cache stays keyed by
its own fingerprint) and is fixed for the set: stems that arrive mid-set change `has_stems`
only, so a replay plans from the same analyses.

## Consequences

- A set starts and plays exactly as before when no separator is available (the sellable
  build's default): no job runs, nothing is logged.
- In the personal build a 107-song folder takes about 70 minutes of separation behind the
  first set (40 s a song, one job while a set plays).
- `commands.jsonl` now carries entries no person sent (caller `stems`); the signal log ignores
  them.
- Playback memory with stems is over the M10 budget until ST-05.
