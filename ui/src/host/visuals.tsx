// Fetching what screens draw (HU-12): each song's detail and waveform once (cached by the
// browser and here), and a transition's detail whenever its recipe changes. A missing
// waveform is asked for again a few seconds later: it is made the first time a song loads.

import { useEffect, useMemo, useRef, useState } from "react";
import { useStatus } from "../api/hooks.tsx";
import type { TransitionDetailView } from "../api/types.gen.ts";
import { useClient } from "../app/deps.tsx";
import { emptyVisuals, type Visuals } from "../display/model.ts";
import { parseWaveform } from "../waveform/data.ts";

const RETRY_MS = 5000;

/** Details and waveforms of `ids`, filled in as they arrive. */
export function useVisuals(ids: string[]): Visuals {
  const client = useClient();
  const epoch = useStatus((s) => s.sessionEpoch);
  const store = useRef<{ epoch: number; v: Visuals; asked: Map<string, number> }>({
    epoch,
    v: emptyVisuals(),
    asked: new Map(),
  });
  if (store.current.epoch !== epoch) {
    store.current = { epoch, v: emptyVisuals(), asked: new Map() };
  }
  const [, bump] = useState(0);
  const key = [...new Set(ids)].sort().join(",");
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` stands for `ids`
  useEffect(() => {
    let live = true;
    const cur = store.current;
    const now = Date.now();
    for (const id of key.split(",").filter(Boolean)) {
      const last = cur.asked.get(id);
      if (cur.v.waveforms.has(id) || (last !== undefined && now - last < RETRY_MS)) continue;
      cur.asked.set(id, now);
      void (async () => {
        try {
          const detail = cur.v.details.get(id) ?? (await client.getTrack(id));
          if (!detail || !live) return;
          cur.v.details.set(id, detail);
          bump((n) => n + 1);
          if (detail.waveform) {
            const buf = await client.getWaveform(id, detail.waveform.key);
            const w = buf ? parseWaveform(buf) : null;
            if (w && live) {
              cur.v.waveforms.set(id, w);
              bump((n) => n + 1);
            }
          }
        } catch {
          // Asked again after RETRY_MS.
        }
      })();
    }
    const retry = setTimeout(() => bump((n) => n + 1), RETRY_MS);
    return () => {
      live = false;
      clearTimeout(retry);
    };
  }, [client, key, epoch]);
  return store.current.v;
}

/** A transition's detail, fetched again when its recipe changes or its measurement arrives. */
export function useTransitionDetail(
  id: string | null,
  recipe: string | null,
  wantMeasured = false,
): TransitionDetailView | null {
  const client = useClient();
  const [detail, setDetail] = useState<TransitionDetailView | null>(null);
  const [tick, setTick] = useState(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new recipe or tick fetches again
  useEffect(() => {
    if (!id) {
      setDetail(null);
      return;
    }
    let live = true;
    void client
      .getTransition(id)
      .then((d) => live && setDetail(d))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [client, id, recipe, tick]);
  // Until measured, look again every few seconds.
  useEffect(() => {
    if (!wantMeasured || !id || detail?.measured) return;
    const t = setTimeout(() => setTick((n) => n + 1), RETRY_MS);
    return () => clearTimeout(t);
  }, [wantMeasured, id, detail]);
  return useMemo(() => (detail && detail.id === id ? detail : null), [detail, id]);
}
