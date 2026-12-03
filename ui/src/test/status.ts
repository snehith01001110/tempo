// Builders for API values in tests.
import type { MetricsView, StatusView, TrackView, TransitionView } from "../api/types.gen.ts";

export const track = (name: string, over: Partial<TrackView> = {}): TrackView => ({
  id: `${name}-id`,
  name,
  title: null,
  artist: null,
  ...over,
});

export const metrics = (over: Partial<MetricsView> = {}): MetricsView => ({
  xruns: 0,
  ring_low_frames: 9000,
  ring_capacity_frames: 9600,
  render_p99_us: 256,
  render_max_us: 600,
  block_budget_us: 2666,
  limiter_reduction_db: 0,
  resyncs: 0,
  plan_errors: 0,
  dropped_timelines: 0,
  output_lufs: -14,
  output_peak_db: -1,
  realtime_refused: 0,
  in_audio_workgroup: true,
  device_buffer_frames: 512,
  page_ins: 0,
  ...over,
});

export const transition = (
  from: string,
  to: string,
  over: Partial<TransitionView> = {},
): TransitionView => ({
  id: `s-1:${from}-${to}`,
  recipe: "0000000000000000",
  template: "blend_bass_swap",
  from: track(from),
  to: track(to),
  start_s: 100,
  pivot_s: 115,
  outgoing_end_s: 130,
  end_s: 130,
  rating: null,
  rateable_until_s: null,
  ...over,
});

export const status = (over: Partial<StatusView> = {}): StatusView => ({
  session_id: "s-1",
  now_s: 10,
  heard_s: 9.8,
  revision: 1,
  playing: { track: track("house_124_am"), position_s: 10, duration_s: 171, rate: 1 },
  transition: null,
  last_transition: null,
  upcoming: [],
  requests: [],
  pending_skip: null,
  library: {
    folder: "/Users/dj/Music/set",
    state: "ready",
    pending: null,
    message: null,
    without_beat_model: 0,
    pool: null,
    starts_after: null,
    starts_in_s: null,
    work: [],
    stems: null,
  },
  metrics: metrics(),
  feedback: {
    set_played: 0,
    set_rated: 0,
    set_up: 0,
    set_down: 0,
    all_played: 0,
    all_rated: 0,
    all_up: 0,
    all_down: 0,
  },
  ...over,
});
