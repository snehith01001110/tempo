// The first real screen: what is playing, what is happening, what comes next, and Skip.

import { shallowEqual, useClock, useStatus } from "../../api/hooks.tsx";
import type { RequestView, TrackView, TransitionView } from "../../api/types.gen.ts";
import { useCommand } from "../../app/commands.ts";
import { clock, countdown, minutes, trackLabel } from "../../design/format.ts";
import { Badge, Button, Panel, ProgressBar } from "../../design/primitives.tsx";
import s from "./now.module.css";
import { TEMPLATE_LABELS } from "./templates.ts";

function Playing() {
  const playing = useStatus((st) => st.status?.playing ?? null);
  const { position_s } = useClock();
  const { send, pending } = useCommand("Skip");
  const connection = useStatus((st) => st.connection);
  if (!playing) {
    return (
      <Panel title="Now playing" className={s.hero}>
        <p className={s.empty}>Nothing yet. The engine is starting the set.</p>
      </Panel>
    );
  }
  const { track, duration_s } = playing;
  const label = trackLabel(track);
  const known = position_s !== null && duration_s !== null;
  return (
    <Panel title="Now playing" className={s.hero}>
      <div className={s.heroTop}>
        <div>
          <h3 className={s.title}>{label}</h3>
          {label !== track.name && <p className={s.subtitle}>{track.name}</p>}
        </div>
        <Button
          variant="primary"
          size="large"
          pending={pending}
          disabled={connection !== "live"}
          onClick={() => void send({ kind: "skip" })}
          title="Leave this track early with an express transition (never a cut), or finish a running transition sooner"
        >
          Skip
        </Button>
      </div>
      {known ? (
        <>
          <ProgressBar
            label="Position in the track"
            value={position_s}
            max={duration_s}
            valueText={`${minutes(position_s)} of ${minutes(duration_s)}`}
          />
          <div className={s.times} aria-hidden="true">
            <span>{minutes(position_s)}</span>
            <span>−{minutes(duration_s - position_s)}</span>
          </div>
        </>
      ) : (
        <p className={s.starting}>Starting: the transition into this track has begun.</p>
      )}
    </Panel>
  );
}

function TrackName({ track }: { track: TrackView }) {
  return <span>{trackLabel(track)}</span>;
}

function Transition() {
  const transition = useStatus((st) => st.status?.transition ?? null);
  const { now_s } = useClock();
  return (
    <Panel title="Transition">
      {transition ? (
        <div className={s.transition}>
          <Badge tone="ok">{TEMPLATE_LABELS[transition.template]}</Badge>
          <div className={s.itemTrack}>
            <TrackName track={transition.from} />
            <span className={s.arrow} aria-hidden="true">
              →
            </span>
            <span className="visually-hidden"> into </span>
            <TrackName track={transition.to} />
          </div>
          <div className={s.meta}>
            {transition.from.name} is out{" "}
            {countdown(transition.outgoing_end_s, now_s ?? transition.outgoing_end_s)}
          </div>
        </div>
      ) : (
        <p className={s.empty}>None running.</p>
      )}
    </Panel>
  );
}

const sameTransitions = (a: TransitionView[], b: TransitionView[]) =>
  a.length === b.length &&
  a.every(
    (t, i) =>
      shallowEqual(t.to, b[i]?.to) && t.template === b[i]?.template && t.start_s === b[i]?.start_s,
  );

function Next() {
  const upcoming = useStatus((st) => st.status?.upcoming ?? [], sameTransitions);
  const { now_s } = useClock();
  return (
    <Panel title="Next">
      {upcoming.length === 0 ? (
        <p className={s.empty}>Planning.</p>
      ) : (
        <ol className={s.list}>
          {upcoming.map((t) => (
            <li key={`${t.to.id}-${t.start_s}`} className={s.item}>
              <span className={s.itemTrack}>
                <TrackName track={t.to} />
              </span>
              <span className={s.meta}>
                {TEMPLATE_LABELS[t.template]} · {countdown(t.start_s, now_s ?? t.start_s)}, at{" "}
                {clock(t.start_s)}
              </span>
            </li>
          ))}
        </ol>
      )}
      <p className={s.meta}>The set beyond this is replanned on every change.</p>
    </Panel>
  );
}

const sameRequests = (a: RequestView[], b: RequestView[]) =>
  a.length === b.length &&
  a.every((r, i) => r.track.id === b[i]?.track.id && r.within === b[i]?.within);

function Requests() {
  const requests = useStatus((st) => st.status?.requests ?? [], sameRequests);
  return (
    <Panel title="Requests">
      {requests.length === 0 ? (
        <p className={s.empty}>None pending.</p>
      ) : (
        <ol className={s.list}>
          {requests.map((r) => (
            <li key={r.track.id} className={s.item}>
              <span className={s.itemTrack}>
                <TrackName track={r.track} />
              </span>
              <span className={s.meta}>
                {r.within === null
                  ? "next"
                  : `within ${r.within} ${r.within === 1 ? "track" : "tracks"}`}
              </span>
            </li>
          ))}
        </ol>
      )}
    </Panel>
  );
}

export function NowPlaying() {
  return (
    <div className={s.grid}>
      <Playing />
      <Transition />
      <Next />
      <Requests />
    </div>
  );
}
