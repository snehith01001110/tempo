# ADR 0054: Analyses stay in the library until the set needs them

Status: Accepted (2026-12-05). M10 PF-06. Amends ADR 0036 (its note that the planner holds
every track's full analysis).

## Context

A live set held every track's full analysis parsed (about 80 KB a track; 180 KB of JSON
stored for a four-minute song) from start-up to the end: + 497 MB at 5,000 tracks and
+ 1,970 MB at 20,000 over a 12-track library (budgets 150 and 400 MB). The planner read `PlanTrack::analysis`
in 18 places, the server built every track's detail view (waveform, phrases, art) at
start-up, and the activity fill (AN-03, ST-06) rewrote each analysis in memory when its
track joined. Start-up also spent most of its time in the planner's first choice, not in the
library (`predict`'s `powf` calls).

## Decision

**A summary per track, in the library.** `TrackSummary` (`dj_core::analysis`) carries what
selection's first pass and the listings read: duration, audible bounds, tempo, grid and meter
confidence, key, loudness, energy and its parts, title, artist and beat tracker; about 500
bytes of JSON. The library keeps it in `analyses.summary` with `summary_version`
(`TrackSummary::VERSION`), written with each complete analysis. A library made before it
gets the columns on open and a summary for every complete analysis without one (or of
another version); an earlier build can still use the library. A trigger drops a summary when
its analysis is rewritten without it (an earlier build re-analysing), so a summary never
outlives its analysis; a track without a summary is summarized from its analysis when asked.

**Indexes hold what start-up reads.** Columns added to `analyses` sit after `outcome` in each
row, so reading them from the table walks the analysis' overflow pages. An index
`analyses_summary (track_id, kind, summary_version, summary)` covers the summary reads and the
counts; `enqueue_stale` reads `kind` through `analyses_kind`.

**The planner keeps summaries; analyses load on demand.** `PlanTrack` is either held (an
`Arc<TrackAnalysis>`: offline commands, tests) or stored (a summary and an `AnalysisSource`
that loads it). The planner's always-held entry per track has the summary, capability, trim
and energy; everything that needs the analysis (pair options, prediction, compile, mashups,
audition) goes through a prepared track made from the loaded analysis and kept in a
fixed-size LRU cache of `PREPARED_CACHE_TRACKS` (128) tracks. Selection's first pass reads
only summaries; the shortlist's analyses are loaded. A stored track whose analysis cannot be
read is planned as one whose analysis failed (a plain crossfade), as a held track without
one is: the set goes on.

**The fill is applied on each read, from sources pinned at join.** `dj`'s
`StoredAnalyses` reads an analysis from the library and fills its activity as a held one is
filled when its track joins, from where its activity came from then (a stems layer, Apple's
activity, or the mix map), pinned per track on first join. The same track reads the same
filled analysis however often it is loaded, so planning stays deterministic, and a held and a
stored set plan the same (a test plans both from one library and compares the timelines). The
last 16 reads are kept besides the planner's cache, for a screen, a record and the transition
details that ask for the same songs.

**Detail views on request.** The API's track detail is built when asked, on the blocking
pool, from the track's analysis, instead of for every track at start-up.

**Prediction makes its constants once.** The filter response's sample frequencies (a static),
each beat's band shares and each 100 ms block's power (per prepared track) are computed once
with the same expressions as before, so the values, and every choice, are bit for bit the
same.

## Consequences

- At 5,000 tracks + 38 MB and 5.9 s to first audio, at 20,000 + 103 MB and 7.4 s (from
  + 497 MB, 16.3 s and + 1,970 MB, 27.6 s); see `docs/acceptance/m10.md`, PF-06.
- What is played is unchanged: the fixture timelines are byte-identical and the acceptance
  tests give the same results. `PLANNER_VERSION` is unchanged.
- An analysis the planner needs costs a read, a parse and its fill when it is not in the
  cache. The cache is sized for a choice's candidates and their lookahead; a smaller one
  would read more often, a larger one would hold more.
- The pair memo (`Planner`'s choices per pair) still grows with the pairs tried; it holds
  choices, not analyses.
