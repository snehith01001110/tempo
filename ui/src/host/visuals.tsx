// Fetching what screens draw (HU-12): each song's detail and waveform once (cached by the
// browser and here), and a transition's detail whenever its recipe changes. A missing
// waveform is asked for again a few seconds later: it is made the first time a song loads.
// Stems arrive while a set plays (ST-04): when the status counts more songs separated, the
// details of songs still without stems are asked for again, and a song whose stems are ready
// gets its stem lanes added to its waveform (SH-10: the four-zone terrain).

import { useEffect, useMemo, useRef, useState } from "react";
import { useStatus } from "../api/hooks.tsx";
import type { TransitionDetailView } from "../api/types.gen.ts";
import { useClient } from "../app/deps.tsx";
import { emptyVisuals, type Visuals } from "../display/model.ts";
import { parseWaveform, type Waveform } from "../waveform/data.ts";

const RETRY_MS = 5000;

/** Whether a waveform carries stem lanes. */
export const hasStemLanes = (w: Waveform | undefined) =>
  !!w?.lanes.some((l) => l.kind === "vocals" || l.kind === "drums");

/** The mix waveform with a stem waveform's lanes added, when both have the same points. */
export function withStems(mix: Waveform, stems: Waveform | null): Waveform {
  if (!stems || stems.points !== mix.points || hasStemLanes(mix)) return mix;
  return { ...mix, lanes: [...mix.lanes, ...stems.lanes] };
}

/** Details and waveforms of `ids`, filled in as they arrive. */
export function useVisuals(ids: string[]): Visuals {
  const client = useClient();
  const epoch = useStatus((s) => s.sessionEpoch);
  const stemsReady = useStatus((s) => s.status?.library?.stems?.ready ?? 0);
  const store = useRef<{
    epoch: number;
    v: Visuals;
    asked: Map<string, number>;
    /** The count of separated songs each detail was fetched at. */
    stemsAt: Map<string, number>;
  }>({ epoch, v: emptyVisuals(), asked: new Map(), stemsAt: new Map() });
  if (store.current.epoch !== epoch) {
    store.current = { epoch, v: emptyVisuals(), asked: new Map(), stemsAt: new Map() };
  }
  const [, bump] = useState(0);
  const key = [...new Set(ids)].sort().join(",");
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` stands for `ids`
  useEffect(() => {
    let live = true;
    const cur = store.current;
    const now = Date.now();
    for (const id of key.split(",").filter(Boolean)) {
      const known = cur.v.details.get(id);
      const wave = cur.v.waveforms.get(id);
      // Stems may have arrived since this detail was fetched.
      const stale = !!known && !known.stems && (cur.stemsAt.get(id) ?? 0) < stemsReady;
      const stemLanes = !!known?.stem_waveform && !!wave && !hasStemLanes(wave);
      const last = cur.asked.get(id);
      if ((wave && !stale && !stemLanes) || (last !== undefined && now - last < RETRY_MS)) continue;
      cur.asked.set(id, now);
      void (async () => {
        try {
          const detail = stale || !known ? await client.getTrack(id) : known;
          if (!detail || !live) return;
          cur.stemsAt.set(id, stemsReady);
          if (detail !== known) {
            cur.v.details.set(id, detail);
            bump((n) => n + 1);
          }
          let mix = cur.v.waveforms.get(id) ?? null;
          if (!mix && detail.waveform) {
            const buf = await client.getWaveform(id, detail.waveform.key);
            mix = buf ? parseWaveform(buf) : null;
          }
          if (!mix || !live) return;
          let w = mix;
          if (detail.stem_waveform && !hasStemLanes(mix)) {
            const buf = await client.getStemWaveform(id, detail.stem_waveform.key);
            w = withStems(mix, buf ? parseWaveform(buf) : null);
          }
          if (live && w !== cur.v.waveforms.get(id)) {
            cur.v.waveforms.set(id, w);
            bump((n) => n + 1);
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
  }, [client, key, epoch, stemsReady]);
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
