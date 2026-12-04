# ADR 0047: Stems played as windows, inside a byte budget

Status: Accepted (2026-12-03). Amends ADR 0043 ("Playing them, until ST-05") and ADR 0037 (the
stem budget); keeps ADR 0017 (stems sum to the track).

## Context

ST-04 loaded a track's four stems whole, resampled, beside its mix, for every track whose clips
had stem lanes: four more buffers the size of the song. On the real set the first stem blend
held 4.8 GB. The M10 budget for playing with stems is 1.2 GB steady and 1.5 GB at peak, and
ADR 0037 set aside 500 MB (`engine.memory.stems_mb`) for stems. A transition moves a stem for
a few bars; the rest of the song plays its stems at unity, which is the mix.

## Decision

**A clip needs stems only where a stem lane is away from 1.** `dj_engine::stem_windows` takes
the output spans where any stem lane is away from unity (a segment between two points counts
if either end is; before the first point and after the last, the held value counts), maps each
through the warp map to the track (its ends and every anchor inside it, both sides of a jump,
so loops are covered), adds 2 s each side (`STEM_WINDOW_MARGIN_S`), and merges what overlaps.
The live process merges the windows of every clip of a track in the timeline it is about to
play, and notes when the first is needed.

**A window is read from the store, and `other` comes from the mix.** The loader decodes only
the window of each stored stem (vocals, drums, bass; `TrackBuffer::load_window`, which seeks
in FLAC and gives the same samples as the whole load) and scales it. `other` is the mix's
span minus the three, so over a window the four sum to the mix by construction, and the file
is never decoded again (the mix is already loaded, PF-04). A stored entry whose length does not
match the loaded mix is refused.

**Outside its windows a deck plays the mix.** The deck reads the window that holds the
position (two frames in from each edge, for the interpolator), the mix otherwise. At an edge
every stem gain is 1, so the switch is a change of float rounding: −136 dB against the
mix-only render on the direct path. On the stretched path the stretcher's phase drifts with
the last bits of its input, as it did with whole stems against the mix, so there the level
across each edge is compared (within 0.01 dB). Whole stems (`StemBuffers::from_audio`) are one
window over the whole track, for the bench and the tests.

**A budget, and a time by which stems must be ready.** In the order they are needed, the
tracks' windows are counted against `engine.memory.stems_mb`. A track whose windows would go
past it, whose stems cannot be read, or whose windows are not loaded one second before they
are first played (`STEMS_READY_MARGIN_S`) has its stems given up for the set: the live
process sends `stems_gone` for it, a logged input like any other (ADR 0043), and the session
replans its transitions in their stemless form. The stems stay stored and the track details
keep showing them. Otherwise a timeline waits for its windows as it waits for its tracks,
while the engine plays the timeline it has.

**The loader takes two kinds of request:** a track (decoded from its file) and a track's stem
windows (read from the store, with the loaded mix). Stems asked for a track already loaded no
longer decode it again.

## Consequences

- Memory with stems is a few transitions' windows, not songs: see `docs/acceptance/m10.md`,
  ST-05, for `dj bench playback` with the bench set's exact stems.
- A track whose stems were given up plays without them until the set ends (or its stems are
  stored again). Audio first: a late stem window never holds a transition back by more than
  the second the margin allows.
- Clips that name their stems as their source (EN-02, ADR 0025) join `stem_windows` with
  their whole played span; without their stems they play the mix if they name the drums,
  nothing otherwise, so a split song never sounds twice.
