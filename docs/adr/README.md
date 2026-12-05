# Architecture decision records

One file per decision: context, decision, consequences. Add one whenever a choice is not covered
by the build brief, and prefer, in order: uninterrupted audio, determinism, simplicity.
Superseded records stay, with their status updated.

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-stack.md) | Technology stack and verified versions | Accepted |
| [0002](0002-licensing.md) | Licensing policy and enforcement | Accepted |
| [0003](0003-inference-runtime.md) | Inference on rten via the beat-this crate; no ort | Accepted |
| [0004](0004-key-detection.md) | DSP-only key detection; S-KEY excluded | Accepted |
| [0005](0005-model-provenance.md) | Pinned third-party ONNX files and model selection | Accepted |
| [0006](0006-config-split.md) | Split configuration; only analysis parameters key the cache | Accepted |
| [0007](0007-beat-grid.md) | Beat-grid policy: downbeat vote, continuous grid, tempo octave, attack invariance | Accepted |
| [0008](0008-structure-prior.md) | Phrase lengths are a prior, not a rule | Accepted |
| [0009](0009-decoder.md) | Decoder trait; identical decoding for analysis and playback | Accepted; amended by 0039 |
| [0010](0010-timeline-format.md) | Timeline JSON format | Accepted; amended by 0025 |
| [0011](0011-library-identity.md) | Track identity, cache key, tag hints, permanent failures | Accepted; amended by 0055 |
| [0012](0012-analysis-evaluation.md) | How analysis is judged against fixtures (alternate octave, DSP abstention) | Accepted, needs review |
| [0013](0013-stretch-path.md) | How a deck uses the time-stretcher: lead alignment, engage early, leave only while silent | Accepted; amended by 0025 |
| [0014](0014-planner.md) | Planner: beat clock and tempo ramps, pair cost, beam search, play_soon routes, loudness-aware fades | Accepted |
| [0015](0015-live-session.md) | Live session: commit point, request conflicts, skip, long sets, dead air, thread rules | Accepted; amended by 0025 |
| [0016](0016-api-and-persistence.md) | API off the audio path, command log, allocation-free metrics, snapshots and resume | Accepted |
| [0017](0017-stems.md) | Stem interfaces: storage, vocal activity, stem playback, vocal handover | Accepted |
| [0018](0018-ui.md) | The operator UI lives in this repository: scope, stack, serving, contract | Accepted |
| [0019](0019-host-and-origin-checks.md) | Host and Origin checks in front of the API (amends 0016) | Accepted |
| [0020](0020-npm-licensing.md) | Licensing policy for npm packages (extends 0002) | Accepted |
| [0021](0021-music-at-run-time.md) | Music is chosen at run time, from the console (amends 0016) | Accepted; amended by 0037 |
| [0022](0022-transition-audit.md) | The transition audit and its scorecard | Accepted; amended by 0050 |
| [0023](0023-mix-map.md) | The mix map | Accepted |
| [0024](0024-stem-separators-and-two-builds.md) | Stem separators, research-only models and the two builds (amends 0002, 0003, 0005, 0006, 0017) | Accepted |
| [0025](0025-loops-jumps-stem-clips-effects.md) | Loops and jumps inside a clip; effects (reverb, echo hold, varispeed, riser); clips that name their stems, a song on two decks (disjoint stems or spans; a split song at its own tempo), added clips with roles (tease, acapella, loop) (amends 0010, 0013, 0015, 0027) | Accepted |
| [0026](0026-skip-as-a-request.md) | Skip asks; the DJ answers | Accepted |
| [0027](0027-transition-records-and-feedback.md) | Transition ids, records and feedback | Accepted; amended by 0025 |
| [0028](0028-track-visuals.md) | Track visuals: waveform, detail, artwork | Accepted |
| [0029](0029-steering.md) | Steering the DJ's choices: take, veto, technique | Accepted |
| [0030](0030-host-ui.md) | The host UI: two surfaces, pure scenes, one encoding, drawing, time | Accepted; amended by 0031 |
| [0031](0031-the-show.md) | The show: one screen, the music as a landscape, a pulse within limits, one theme (amends 0018, 0030) | Accepted |
| [0032](0032-musical-events.md) | Musical events in the analysis: breakdowns, builds, drops, section labels, the hook (amends 0008, 0023) | Accepted |
| [0033](0033-techniques-variety-pacing.md) | Techniques with parameters, declarations and variants; variety and pacing (amends 0014, 0022) | Accepted |
| [0034](0034-audition.md) | Audition: render, check, repair before a transition plays (amends 0014, 0022) | Accepted; amended by 0050 |
| [0035](0035-mashups.md) | Mashups: the map (vocal notes against shifted music notes per beat, by role, stored per pair with its inputs) and the passage (one song's vocal over the other's instrumental for 16 or 32 bars, one clip per song, never two vocals); partners told to selection, wow above a threshold, repairs to an acapella bridge then a blend (extends 0033, 0034, 0051) | Accepted |
| [0036](0036-selection-and-style.md) | Choosing the next song and the style value: one number from 0 to 1 that moves how long a song plays, the moment budget, the families offered, the waves, tempo and pitch limits; energy from the sound character; spread, range, stems and partners in the song choice; links between songs (TX-11) (amends 0014, 0033; extends 0035, 0050) | Accepted |
| [0037](0037-memory-and-background-work.md) | Memory and background work on an 8 GB Mac: analysis in pieces, workers by memory, priority by what plays, a set that starts on the first tracks (amends 0011, 0015, 0021) | Accepted; amended by 0047, 0049, 0055 |
| [0038](0038-real-time-render-thread.md) | Real-time scheduling for the render thread: a time-constraint policy, the device's audio workgroup, an explicit device buffer (amends 0015); amended in M10: the stretcher's computation split, one engagement per block, the live ring measured | Accepted |
| [0039](0039-decoders-in-the-sellable-build.md) | Decoders in the sellable build: one routing table, AAC and ALAC through AudioToolbox, no AAC decoder compiled in, protected files refused (amends 0009) | Accepted |
| [0040](0040-app-bundle-updates-and-licence.md) | The app bundle (a Swift shell, the engine as a child, the token kept in two processes), signing and updates (Sparkle, off by default), and the licence file (built, off by default, Ed25519, offline, a trial) | Accepted; amended by 0055 |
| [0041](0041-key-notation-and-product-vocabulary.md) | Key notation (Open Key and names; letter codes off in the sellable build), and one place for the product's name (amends 0016, 0022) | Accepted |
| [0042](0042-sung-words.md) | Sung words: measured with Whisper on rten, not built; if ever built, they stay local | Accepted |
| [0043](0043-stems-in-the-background.md) | Stems in the background: one job under the scheduler, arrival as a logged input, the stems layer, stem waveforms (extends 0024, 0037; amends 0017, 0028) | Accepted |
| [0044](0044-output-device-format.md) | The output device's own rate and channels, a converter in the callback, paced reopens (amends 0015, 0038) | Accepted |
| [0045](0045-system-activity-analysis.md) | Apple's activity analysis as the sellable build's ears; the seat for a licensed splitter (extends 0024) | Accepted |
| [0046](0046-headroom-and-staggered-stretchers.md) | Headroom for three and four decks (the limiter hold in the audit, gain staging at compile time), the stretchers' steps staggered across decks, helpers for every lane (extends 0013, 0022, 0038) | Accepted |
| [0047](0047-stem-windows.md) | Stems played as windows where a stem lane moves, `other` from the mix, inside a byte budget and a ready-by time; stemless replans as a logged input (amends 0037, 0043) | Accepted |
| [0048](0048-the-sellable-build-proves-itself.md) | The sellable build proves itself: a check of the bundle (with a self-test that breaks each condition), run by every release, a dry run of the whole path, and the one allowed copy of an old field name (extends 0024, 0039, 0040, 0041) | Accepted |
| [0049](0049-large-blocks-go-back-at-once.md) | Large blocks go back to the system at once: the `dj` binary maps blocks of 8 MB or more itself (amends 0037) | Accepted |
| [0050](0050-leave-and-enter-like-a-dj.md) | Leave and enter like a DJ: the planner reads the vocal lines and predicts S6 and S11, exits after hooks and lines, late entries onto a drop for a moment, half phrases for short families, the misfit term, the fallback (amends 0022, 0034) | Accepted |
| [0051](0051-techniques-that-use-the-stems.md) | Techniques that use the stems: five families and a vocal-only echo-out, their handovers outside vocal lines, stemless forms where they exist; offline renders, the audition and the audit hear the stems; V7 computed (extends 0025, 0033, 0034) | Accepted |
| [0052](0052-tease-and-recall-and-loop-in.md) | Tease and recall (the hook's strongest bars under A on a third deck, part of its transition) and the loop-in (one bar of B's beat looped under A, then released); half a moment each (extends 0025, 0033, 0034, 0051) | Accepted |
| [0053](0053-big-moments.md) | Big moments: echo hold, reverb wash, roll, drop swap, double drop and reset as across-the-gap alternatives to the echo-out, landing at B's body level; the riser's and the reset's restraint; S10 through jumps and a double drop's S3 on the mix (extends 0022, 0025, 0033, 0050) | Accepted |
| [0054](0054-analyses-stay-in-the-library.md) | Analyses stay in the library until the set needs them: a summary per track in the library (kept in step by a trigger, read through a covering index), the planner holds summaries and loads analyses through a fixed-size cache, the activity fill applied on each read from sources pinned at join, detail views on request (amends 0036) | Accepted |
| [0055](0055-analysis-workers-end-with-their-parent.md) | Analysis workers end with the process that started them: a pipe and the parent's pid watched mid-track, a process group of their own (a stopped orphan is woken), SIGTERM caught, the track put back without an attempt; the parent ends its workers when it ends (amends 0011, 0037, 0040) | Accepted |
