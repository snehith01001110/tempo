// The inspector on the live console (SH-07): the next transition (the pending skip's, else the
// first planned) when opened with no id, or the one asked for; its songs' details and
// waveforms; the set clock for "now"; Take for the next one's other candidates.

import { createContext, useCallback, useContext, useMemo } from "react";
import { shallowEqual, useClock, useStatus } from "../api/hooks.tsx";
import type { TrackView } from "../api/types.gen.ts";
import { useCommand } from "../app/commands.ts";
import { useLibrary } from "../app/library.tsx";
import { useTransitionDetail, useVisuals } from "../host/visuals.tsx";
import { Inspector } from "./Inspector.tsx";

/** Opens the inspector on a transition by id (the set log's rows use it, under a sheet). */
export const InspectContext = createContext<((id: string) => void) | null>(null);

/** The way into the inspector, where there is one. */
export const useInspect = () => useContext(InspectContext);

export function LiveInspector({ id, onClose }: { id: string | null; onClose: () => void }) {
  const next = useStatus((st) => {
    const t = st.status?.pending_skip?.transition ?? st.status?.upcoming[0] ?? null;
    return { id: t?.id ?? null, recipe: t?.recipe ?? null };
  }, shallowEqual);
  const isNext = id === null || id === next.id;
  const target = id ?? next.id;
  // A past one is fetched again until it is measured.
  const detail = useTransitionDetail(target, isNext ? next.recipe : null, !isNext);
  const lib = useLibrary();
  const names = useMemo(() => {
    const m = new Map<string, TrackView>();
    if (lib.kind === "ready") for (const t of lib.library.tracks) m.set(t.id, t);
    return m;
  }, [lib]);
  const ids = useMemo(
    () => (detail ? [detail.from, detail.to, ...detail.shortlist.map((c) => c.track)] : []),
    [detail],
  );
  const visuals = useVisuals(ids);
  // Now, in half seconds: the dot on the curves moves, the panel is not drawn ten times a second.
  const { now_s } = useClock();
  const now = Math.floor((now_s ?? 0) * 2) / 2;
  const take = useCommand("Take");
  const send = take.send;
  const onTake = useCallback((track: string) => void send({ kind: "take", track }), [send]);
  const live = useStatus((st) => st.connection === "live");
  return (
    <Inspector
      detail={detail}
      visuals={visuals}
      loaded={visuals.details.size + visuals.waveforms.size}
      names={names}
      now={now}
      next={isNext}
      onTake={onTake}
      takeDisabled={!live || take.pending}
      onClose={onClose}
    />
  );
}
