# HTTP and WebSocket API

`dj serve <dir>` plays a live set and answers on `--listen` (default `127.0.0.1:7878`). The
API runs on its own thread and never touches the audio path (ADR 0016). There is no
authentication yet: bind it to localhost or a trusted network.

## Commands

`POST /v1/commands` with a JSON body:

| Field | Type | Meaning |
|---|---|---|
| `caller` | string | Who sends it (operator, booth tablet, later a guest). Recorded in the command log. |
| `request_id` | string | Chosen by the caller, echoed in the acknowledgement. |
| `idempotency_key` | string, optional | Commands with the same key are applied once; a repeat gets the first acknowledgement. The `Idempotency-Key` header fills it when the body leaves it out. |
| `kind` | `play_next`, `play_soon`, `skip`, `status` | What is asked. |
| `track` | string | For `play_next` and `play_soon`: a track id (64 hex digits) or file name (or an unambiguous start of it). |
| `within` | integer, optional | For `play_soon`: the deadline in tracks (default `planner.requests.play_soon_default_within`). |

```sh
curl -s -X POST localhost:7878/v1/commands -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: booth-17' \
  -d '{"caller":"booth","request_id":"17","kind":"play_soon","track":"house_124","within":2}'
```

Response `200`:

```json
{"request_id":"17","accepted":true,"effective_at_s":412.6,"message":"within 2 tracks"}
```

The response fields:

- `effective_at_s` is the output time at which the command audibly takes effect, in seconds
  since the set started.
- `accepted: false` carries the reason in `message`. Examples: an unknown or already played
  track, or a `play_soon` whose deadline would break an earlier one.

Error statuses:

- `400` or `422`: the body is malformed.
- `503`: the control loop did not answer within 2 s.

Semantics (ADR 0015):

- **`play_next`:** the track is the very next one mixed in. If that would push an earlier
  `play_soon` past its deadline, it goes right after that track, and the message says so.
- **`play_soon`:** the track comes within `within` tracks. Bridge tracks are used only when
  they make the worst transition better by the configured margin.
- **`skip`:** a running transition finishes within 4–8 beats. Otherwise an express transition
  (never a cut) starts within `skip_max_wait_beats`.
- **`status`:** changes nothing.

## Status

`GET /v1/status` returns the latest status:

```json
{
  "now_s": 412.3,
  "revision": 57,
  "playing": {"id": "5f81…", "name": "house_124_am"},
  "transition": {"template": "blend_bass_swap", "from": {…}, "to": {…}, "start_s": 398.1, "outgoing_end_s": 413.6},
  "upcoming": [{"template": "echo_out", "from": {…}, "to": {…}, "start_s": 560.2, "outgoing_end_s": 562.4}],
  "metrics": {"xruns": 0, "ring_low_frames": 9216, "ring_capacity_frames": 9600, "render_p99_us": 256,
              "render_max_us": 610, "block_budget_us": 2666, "limiter_reduction_db": 0.4,
              "resyncs": 0, "plan_errors": 0, "dropped_timelines": 0}
}
```

`template` is one of the planner's techniques in snake case (`blend_bass_swap`,
`quick_blend`, `tempo_ramp_blend`, `echo_out`, …); the schema lists them all.

`GET /v1/events` is a WebSocket. It sends the status as a JSON text message on connect and
again whenever it changes. The control loop publishes every 20 ms; unchanged states are not
re-sent.

## Schema

`schemas/api.schema.json` describes every type above, one definition each under `$defs`:
`ApiCommand` as the server reads it, and `Ack` and `StatusView` (with the types they contain)
as the server writes them. In a response every field is present; a missing value is `null`.
It is generated from `dj-server` and checked by its tests; the UI's TypeScript types are
generated from it (ADR 0018). Regenerate with `DJ_UPDATE_GOLDEN=1 cargo test -p dj-server`.

## Metrics

`GET /v1/metrics` returns Prometheus text format:

| Metric | Meaning |
|---|---|
| `dj_xruns_total` | Device underruns since start. |
| `dj_ring_low_frames` | Fewest frames left in the render ring at a device callback, over the last second. |
| `dj_ring_capacity_frames` | Ring size (render look-ahead). |
| `dj_render_p99_microseconds` | 99th percentile block render time (upper bucket edge). |
| `dj_render_max_microseconds` | Longest block render time. |
| `dj_block_budget_microseconds` | Real-time budget of one 128-frame block. |
| `dj_limiter_reduction_db` | Deepest limiter gain reduction over the last second. |
| `dj_stretcher_resyncs_total` | Stretcher re-seeks (each a planner bug). |
| `dj_plan_errors_total` | Plans not applied, and dead-air interventions. |
| `dj_dropped_timelines_total` | Timelines dropped by the renderer. |
| `dj_position_seconds`, `dj_timeline_revision` | Where the set is. |

## Persistence

In `--state-dir` (default `$DJ_HOME`):

- `session.json` is written atomically every `engine.output.persist_interval_ms` and on exit.
  It holds the sounding track and its position, the tracks played before it, the forced queue
  and the `play_soon` deadlines.
- `commands.jsonl` gets one line per command: arrival time, the command with its caller,
  request id and idempotency key, and the acknowledgement.

`dj play --resume` or `dj serve --resume` starts from `session.json`. The track fades in over
2 s at its saved position, with history, queue and deadlines kept.
