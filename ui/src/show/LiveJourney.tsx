// The journey on the live console (SH-09): the set log (fetched again when a transition is
// played or rated, and every 10 s), the running and planned transitions and the playing song
// from the status, each song's energy from the library. The position moves once a second.

import { useEffect, useMemo, useState } from "react";
import { shallowEqual, useStatus } from "../api/hooks.tsx";
import type { SetLogEntry } from "../api/types.gen.ts";
import { useClient } from "../app/deps.tsx";
import { useLibrary } from "../app/library.tsx";
import { JourneyStrip } from "./JourneyStrip.tsx";
import { describeJourney } from "./journey.ts";

/** The set log, kept fresh. */
function useSetLog(): SetLogEntry[] {
  const client = useClient();
  const played = useStatus((st) => st.status?.feedback.set_played ?? 0);
  const rated = useStatus((st) => st.status?.feedback.set_rated ?? 0);
  const epoch = useStatus((st) => st.sessionEpoch);
  const [log, setLog] = useState<SetLogEntry[]>([]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: fetched again when played or rated
  useEffect(() => {
    let live = true;
    const get = () =>
      client
        .getSetLog()
        .then((v) => live && setLog(v.transitions))
        .catch(() => undefined);
    void get();
    const t = setInterval(get, 10_000);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, [client, played, rated, epoch]);
  return log;
}

export function LiveJourney({ onOpen }: { onOpen?: (id: string) => void }) {
  const log = useSetLog();
  const lib = useLibrary();
  const plan = useStatus(
    (st) => ({
      running: st.status?.transition ?? null,
      upcoming: st.status?.upcoming ?? null,
      track: st.status?.playing?.track ?? null,
      duration: st.status?.playing?.duration_s ?? null,
    }),
    shallowEqual,
  );
  // Whole seconds: the strip is 24 px tall and a song is a few dozen pixels wide.
  const second = useStatus((st) => Math.floor(st.status?.playing?.position_s ?? -1));
  const energy = useMemo(() => {
    const m = new Map<string, number | null>();
    if (lib.kind === "ready") for (const t of lib.library.tracks) m.set(t.id, t.energy);
    return (id: string) => m.get(id) ?? null;
  }, [lib]);
  const journey = useMemo(
    () =>
      describeJourney({
        played: log,
        running: plan.running,
        upcoming: plan.upcoming ?? [],
        playing: plan.track
          ? {
              track: plan.track,
              position_s: second < 0 ? null : second,
              duration_s: plan.duration,
            }
          : null,
        energy,
      }),
    [log, plan, second, energy],
  );
  return <JourneyStrip journey={journey} {...(onOpen ? { onOpen } : {})} />;
}
