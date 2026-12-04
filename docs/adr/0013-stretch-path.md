# ADR 0013: How a deck uses the time-stretcher

Status: Accepted (2026-12-01); amended by ADR 0025 (a jump marked in the warp map is played
through the stretcher without a re-seek)

## Context

A deck follows its clip's warp map: output sample `t` plays source frame `S(t)`. When the
ratio `S'(t)` is 1 and pitch is 0, reading the source directly ("bypass") is exact and costs
nothing. Otherwise the deck needs the time-stretcher (Signalsmith Stretch, ADR 0001), which:

- has latency (2,880 input + 2,880 output samples at 48 kHz) and needs history before its
  output is valid;
- preserves where transients land, but not the fine phase of the waveform. While the ratio is
  not 1, its output phase advances at the output rate while the source phase advances at the
  source rate. After 2 s at ratio 1.02, a 440 Hz tone in the stretched path is about 216° away
  from the same tone read directly at `S(t)`.

The last point decides the design. Crossfading two copies of the same audio with an arbitrary
phase relationship cancels: measured on a 440 Hz sine, a 20 ms linear crossfade from the
stretched path back to bypass dipped −9.4 dB. On a sustained bass note at 180°, the dip
approaches silence. No crossfade curve fixes this.

## Decision

1. **Alignment by lead, not by delay.** Both paths target the warp map. The stretcher's input
   cursor at the end of each block is `S(t_end + output_latency) + input_latency`, recomputed
   every block, so the stretcher's latency is compensated in advance. Error cannot accumulate,
   and the bypass path is never delayed. Measured: clicks land within 0.49 ms of the warp
   target at constant and ramped ratios. The brief proposed the opposite: delay the bypass path
   by the stretcher's latency. That also aligns the paths, but it puts every deck's output
   120 ms behind timeline time, and it needs a 5,760-frame delay line per deck. The timeline
   gives the future warp, so leading costs neither.
2. **Engage early, fade in once warm.** The deck looks 200 ms ahead in its timeline. It
   engages the stretcher (reset, then seek with pre-roll) when a ratio or pitch change is
   coming. It crossfades to it (20 ms, linear) only after `input + output latency + 20 ms`.
   At that moment the stretcher has run at ratio 1 since it was engaged, so it is still
   phase-locked to the source and the crossfade is seamless (measured level range ±0.3 dB).
3. **Leave the stretcher only while silent.** Once engaged, a deck stays on the stretched path
   while it is audible, including at ratio 1, where the phase offset stays constant. It returns
   to bypass where its fader is below −80 dB or it is outside its clip. There the switch
   cannot be heard and the next engagement re-locks the phase.
4. **No warning, no gap.** If a timeline swap needs the stretcher immediately, the bypass path
   (resampling, so pitch follows the ratio, like vinyl) carries the deck until the stretcher
   is warm. Measured: worst dip −1.7 dB on a sine.
5. **Source jumps re-seek.** If the stretcher's input cursor is more than
   `engine.stretch.max_drift_ms` away from the warp target (only possible when a timeline
   swap moves the source position), the deck re-seeks the stretcher and counts it in
   `Engine::stretcher_resyncs`. A jump is a planner bug; the engine keeps playing.

## Consequences

- After any tempo change, a track plays through the stretcher until its deck is next silent.
  Usually that is the rest of the track. Signalsmith at ratio 1 is not bit-transparent.
  Whether it is audibly transparent needs ears, so it is on the listening checklist.
- CPU cost assumes every deck may be stretched at once; the render-speed test measures exactly
  that (two decks stretched, one pitch-shifted, with full effects).
- The planner should keep source positions continuous across timeline revisions and give
  ratio changes at least 200 ms of notice. Neither is required for uninterrupted audio.
- Signalsmith's `peaks` vector can grow inside `process()`. The stretcher is warmed up with
  noise at construction, and a test checks that the heap does not grow over 2,000 process
  calls (dj-dsp `stretch_alloc`). An upstream `reserve` would remove the residual risk
  (backlog).
