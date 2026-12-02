// The first real screen: what is playing, what is happening, what comes next, and Skip.

import { shallowEqual, useClock, useStatus } from "../../api/hooks.tsx";
import type { RequestView, TrackView, TransitionView } from "../../api/types.gen.ts";
import { useCommand } from "../../app/commands.ts";
import { folderName, useLibraryStatus, useMusicAction, usePickFolder } from "../../app/music.tsx";
import { clock, countdown, minutes, trackLabel } from "../../design/format.ts";
import { Badge, Button, Panel, ProgressBar } from "../../design/primitives.tsx";
import s from "./now.module.css";
import { RateCard } from "./RateCard.tsx";
import { TEMPLATE_LABELS } from "./templates.ts";

function Playing() {
  const playing = useStatus((st) => st.status?.playing ?? null);
  const { position_s } = useClock();
  const { send, pending } = useCommand("Skip");
  const connection = useStatus((st) => st.connection);
  if (!playing) return <NothingPlaying />;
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
          title="Ask the DJ to leave this track at the next good moment, within a minute; press again for sooner. During a transition, finish it sooner"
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

/** After Stop: resume where it stopped, start the folder over, or choose other music. */
function Stopped({ folder }: { folder: string | null }) {
  const { run, pending } = useMusicAction();
  const live = useStatus((st) => st.connection === "live");
  return (
    <Panel title="Now playing" className={s.hero}>
      <h3 className={s.title}>Stopped</h3>
      <p className={s.subtitle}>
        {folderName(folder)} is saved where it stopped. The engine is still running; nothing is
        playing.
      </p>
      <div className={s.actions}>
        <Button
          variant="primary"
          size="large"
          pending={pending === "resume"}
          disabled={!live || pending !== null}
          onClick={() => void run("resume")}
        >
          Resume
        </Button>
        <Button
          size="large"
          pending={pending === "play"}
          disabled={!live || pending !== null}
          onClick={() => void run("play")}
        >
          Start over
        </Button>
      </div>
    </Panel>
  );
}

/** Before a set plays: choose music, or wait for it to be analysed. */
function NothingPlaying() {
  const lib = useLibraryStatus();
  const { pick, pending } = usePickFolder();
  const connection = useStatus((st) => st.connection);
  const button = (label: string) => (
    <Button
      variant="primary"
      size="large"
      pending={pending}
      disabled={connection === "offline" || connection === "stale"}
      onClick={() => void pick()}
    >
      {pending ? "Choose in the picker…" : label}
    </Button>
  );
  if (lib.state === "analysing") {
    return (
      <Panel title="Now playing" className={s.hero}>
        <h3 className={s.title}>Getting {folderName(lib.folder)} ready</h3>
        <p className={s.subtitle}>
          Analysing the tracks: tempo, beats, key and sections.
          {lib.pending === null ? "" : ` ${lib.pending} left.`} The set starts as soon as it is
          done.
        </p>
      </Panel>
    );
  }
  if (lib.state === "stopped") {
    return <Stopped folder={lib.folder} />;
  }
  if (lib.state === "failed") {
    return (
      <Panel title="Now playing" className={s.hero}>
        <h3 className={s.title}>{folderName(lib.folder)} could not be played</h3>
        <p className={s.subtitle}>{lib.message}</p>
        <div>{button("Choose another folder")}</div>
      </Panel>
    );
  }
  if (lib.state === "ready") {
    // A set is starting; its first status is on its way.
    return (
      <Panel title="Now playing" className={s.hero}>
        <p className={s.empty}>Starting the set…</p>
      </Panel>
    );
  }
  return (
    <Panel title="Now playing" className={s.hero}>
      <h3 className={s.title}>No music yet</h3>
      <p className={s.subtitle}>
        Choose a folder of music on this Mac. dj analyses it once, then mixes it into a set.
      </p>
      <div>{button("Choose a music folder")}</div>
    </Panel>
  );
}

function TrackName({ track }: { track: TrackView }) {
  return <span>{trackLabel(track)}</span>;
}

function Transition() {
  const transition = useStatus((st) => st.status?.transition ?? null);
  const skip = useStatus((st) => st.status?.pending_skip ?? null);
  const { now_s } = useClock();
  return (
    <Panel title="Transition">
      {transition === null && skip !== null ? (
        <div className={s.transition}>
          <Badge tone="warn">{skip.sooner ? "Skipping sooner" : "Skipping"}</Badge>
          <div className={s.itemTrack}>
            <span className="visually-hidden">Into </span>
            <TrackName track={skip.transition.to} />
          </div>
          <div className={s.meta}>
            {TEMPLATE_LABELS[skip.transition.template]} ·{" "}
            {countdown(skip.transition.start_s, now_s ?? skip.transition.start_s)}, at{" "}
            {clock(skip.transition.start_s)}
            {skip.sooner ? "" : ". Press Skip again for sooner."}
          </div>
        </div>
      ) : transition ? (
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
      <RateCard />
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
  const hasSet = useStatus((st) => st.status?.playing != null);
  if (!hasSet) {
    return (
      <div className={s.grid}>
        <NothingPlaying />
      </div>
    );
  }
  return (
    <div className={s.grid}>
      <Playing />
      <Transition />
      <Next />
      <Requests />
    </div>
  );
}
