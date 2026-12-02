// The Now view: the control screen while a set plays (HU-17); before that, choosing music,
// waiting for analysis, or resuming after Stop.

import { useStatus } from "../../api/hooks.tsx";
import { folderName, useLibraryStatus, useMusicAction, usePickFolder } from "../../app/music.tsx";
import { ControlScreen } from "../../control/ControlScreen.tsx";
import { Button, Panel } from "../../design/primitives.tsx";
import s from "./now.module.css";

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

export function NowPlaying() {
  const hasSet = useStatus((st) => st.status?.playing != null);
  if (!hasSet) {
    return (
      <div className={s.grid}>
        <NothingPlaying />
      </div>
    );
  }
  return <ControlScreen />;
}
