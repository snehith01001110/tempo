// The library (HU-19), a sheet over the show (SH-08): every playable song, searchable and
// sortable, quick at thousands of songs (only the rows in view are mounted, and only their
// details are fetched). Each row: the song and its artist, its small strip (loudness end to
// end), tempo, key, energy, length, what it can be mixed with, whether it has stems, and Next
// and Soon. One quiet line counts what is still being analysed. Open a song to see its shape,
// sections, mix points and, when it cannot be beat-matched, why, in plain words.

import { useEffect, useMemo, useRef, useState } from "react";
import { useStatus } from "../../api/hooks.tsx";
import type { LibraryTrack, TrackDetailView } from "../../api/types.gen.ts";
import { useCommand } from "../../app/commands.ts";
import { useClient } from "../../app/deps.tsx";
import { useLibrary } from "../../app/library.tsx";
import { Artwork } from "../../design/Artwork.tsx";
import { trackLabel } from "../../design/format.ts";
import {
  type KeyNotation,
  keyOrder,
  keyText,
  offeredKeyNotations,
  setKeyNotation,
  useKeyNotation,
  useLetterCodesAllowed,
} from "../../design/keys.ts";
import { Button, Panel } from "../../design/primitives.tsx";
import { fixed, mss } from "../../host/kit.tsx";
import { useVisuals } from "../../host/visuals.tsx";
import { Overview } from "../../waveform/Overview.tsx";
import s from "./library.module.css";

/** Row height, px (the list positions rows by it). */
export const ROW_PX = 48;
/** Rows mounted beyond the visible ones, each side. */
const OVERSCAN = 8;

type Key = "name" | "artist" | "bpm" | "key_code" | "energy" | "duration_s";
const COLUMNS: { key: Key; label: string }[] = [
  { key: "name", label: "Song" },
  { key: "artist", label: "Artist" },
  { key: "bpm", label: "BPM" },
  { key: "key_code", label: "Key" },
  { key: "energy", label: "Energy" },
  { key: "duration_s", label: "Length" },
];

export const CAPABILITY: Record<LibraryTrack["capability"], string> = {
  full: "any technique",
  unsynced_only: "no beat-matching",
  plain_crossfade_only: "crossfade only",
};

/** The tracks matching `q` (title, artist, file name), sorted by `key`. */
export function filterSort(
  tracks: LibraryTrack[],
  q: string,
  key: Key,
  asc: boolean,
): LibraryTrack[] {
  const needle = q.trim().toLowerCase();
  const hit = needle
    ? tracks.filter((t) =>
        [t.name, t.title, t.artist].some((x) => x?.toLowerCase().includes(needle)),
      )
    : tracks;
  const v = (t: LibraryTrack): string | number => {
    if (key === "name") return trackLabel(t).toLowerCase();
    // Keys sort round the circle of fifths, unknown keys last.
    if (key === "key_code") return keyOrder(t.key_code) ?? Number.POSITIVE_INFINITY;
    const x = t[key];
    return x === null || x === undefined
      ? typeof tracks[0]?.[key] === "number"
        ? Number.POSITIVE_INFINITY
        : "~"
      : x;
  };
  return [...hit].sort((a, b) => {
    const [x, y] = [v(a), v(b)];
    const c =
      typeof x === "number" && typeof y === "number" ? x - y : String(x).localeCompare(String(y));
    return asc ? c : -c;
  });
}

function Inspect({ track, onClose }: { track: LibraryTrack; onClose: () => void }) {
  const notation = useKeyNotation();
  const visuals = useVisuals(useMemo(() => [track.id], [track.id]));
  const d = visuals.details.get(track.id);
  return (
    <Panel title={`Song: ${trackLabel(track)}`} flat className={s.song}>
      <div className={s.inspect}>
        {/* Neutral: no colour stands for a key over the show (ADR 0031). */}
        <Artwork id={track.id} art={d?.art ?? false} size="96px" />
        <dl className={s.facts}>
          <dt>BPM</dt>
          <dd>{fixed(track.bpm, 1)}</dd>
          <dt>Key</dt>
          <dd>
            {keyText(track, notation, "long")}
            {d?.key_confidence != null ? ` · ${Math.round(d.key_confidence * 100)} % sure` : ""}
          </dd>
          <dt>Length</dt>
          <dd>{mss(track.duration_s)}</dd>
          <dt>Loudness</dt>
          <dd>{d?.integrated_lufs != null ? `${d.integrated_lufs.toFixed(1)} LUFS` : "—"}</dd>
          <dt>Mixing</dt>
          <dd>{d?.limited_because ?? CAPABILITY[track.capability]}</dd>
          <dt>Stems</dt>
          <dd>{d ? (d.stems ? "separated" : "not separated") : "—"}</dd>
        </dl>
        <Button onClick={onClose}>Close</Button>
      </div>
      {d ? (
        <Overview detail={d} position={null} height="64px" />
      ) : (
        <p className={s.muted}>Loading…</p>
      )}
      {d?.mix_map && (
        <p className={s.muted}>
          {d.mix_map.points.length} places to mix at · body level {d.mix_map.body_lufs.toFixed(1)}{" "}
          LUFS · starts {d.mix_map.intro.replace("_", " ")}
        </p>
      )}
    </Panel>
  );
}

/** Details of the songs in view, fetched once each per engine session (no waveforms). */
function useDetails(ids: string[]): Map<string, TrackDetailView> {
  const client = useClient();
  const epoch = useStatus((st) => st.sessionEpoch);
  const store = useRef<{ epoch: number; got: Map<string, TrackDetailView>; asked: Set<string> }>({
    epoch,
    got: new Map(),
    asked: new Set(),
  });
  if (store.current.epoch !== epoch) store.current = { epoch, got: new Map(), asked: new Set() };
  const [, bump] = useState(0);
  const key = ids.join(",");
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` stands for `ids`
  useEffect(() => {
    let live = true;
    const cur = store.current;
    for (const id of key.split(",").filter(Boolean)) {
      if (cur.asked.has(id)) continue;
      cur.asked.add(id);
      client.getTrack(id).then(
        (d) => {
          if (!d) return;
          cur.got.set(id, d);
          if (live) bump((n) => n + 1);
        },
        () => cur.asked.delete(id),
      );
    }
    return () => {
      live = false;
    };
  }, [client, key, epoch]);
  return store.current.got;
}

/** Loudness from start to end as a neutral bar (lane colours mean sound in the show). */
export function MiniStrip({ detail }: { detail: TrackDetailView | undefined }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const c = ref.current;
    const ctx = c && typeof c.getContext === "function" ? c.getContext("2d") : null;
    if (!c || !ctx || !detail) return;
    const r = c.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const w = Math.max(1, Math.round(r.width));
    const h = Math.max(1, Math.round(r.height));
    c.width = w * dpr;
    c.height = h * dpr;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    const v = detail.overview.values;
    if (v.length === 0) return;
    ctx.fillStyle = "rgba(230,233,240,0.7)";
    for (let x = 0; x < w; x++) {
      const a = Math.floor((x / w) * v.length);
      const b = Math.max(a + 1, Math.floor(((x + 1) / w) * v.length));
      let m = 0;
      for (let i = a; i < b; i++) m = Math.max(m, v[i] ?? 0);
      // The quietest third of the scale is near silence: drawn as nothing.
      const level = Math.max(0, (m / 255 - 1 / 3) * 1.5);
      const bar = Math.max(1, level * h);
      ctx.fillRect(x, (h - bar) / 2, 1, bar);
    }
  }, [detail]);
  return <canvas ref={ref} className={s.mini} />;
}

/** How keys are shown, everywhere in the console (ADR 0041); kept in this browser. */
export function KeyNotationSetting() {
  const notation = useKeyNotation();
  // Re-render when the build's answer arrives: it adds or removes a choice.
  useLetterCodesAllowed();
  return (
    <label className={s.notation}>
      <span>Keys</span>
      <select
        aria-label="Show keys as"
        value={notation}
        onChange={(e) => setKeyNotation(e.target.value as KeyNotation)}
      >
        {offeredKeyNotations().map((n) => (
          <option key={n.value} value={n.value}>
            {n.label}
          </option>
        ))}
      </select>
    </label>
  );
}

/** The quiet line: how many songs, and how many are still being analysed. */
function countLine(shown: number, all: number, pending: number | null, analysing: boolean) {
  const songs = shown === all ? `${all} playable tracks` : `${shown} of ${all} playable tracks`;
  if (!analysing) return songs;
  return pending === null
    ? `${songs} · more being analysed`
    : `${songs} · ${pending} still being analysed`;
}

export function Library() {
  const lib = useLibrary();
  const status = useStatus((st) => st.status?.library ?? null);
  const [q, setQ] = useState("");
  const [sort, setSort] = useState<{ key: Key; asc: boolean }>({ key: "name", asc: true });
  const [open, setOpen] = useState<LibraryTrack | null>(null);
  const [scroll, setScroll] = useState(0);
  const [height, setHeight] = useState(600);
  const box = useRef<HTMLDivElement>(null);
  const next = useCommand("Play next");
  const soon = useCommand("Play soon");
  const notation = useKeyNotation();
  const tracks = lib.kind === "ready" ? lib.library.tracks : [];
  const rows = useMemo(() => filterSort(tracks, q, sort.key, sort.asc), [tracks, q, sort]);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    setHeight(el.clientHeight || 600);
    const ro =
      typeof ResizeObserver === "function"
        ? new ResizeObserver(() => setHeight(el.clientHeight || 600))
        : null;
    ro?.observe(el);
    return () => ro?.disconnect();
  }, []);
  const first = Math.max(0, Math.floor(scroll / ROW_PX) - OVERSCAN);
  const last = Math.min(rows.length, Math.ceil((scroll + height) / ROW_PX) + OVERSCAN);
  const inView = rows.slice(first, last);
  const details = useDetails(useMemo(() => inView.map((t) => t.id), [inView]));
  if (lib.kind === "loading") return <p className={s.muted}>Loading the library…</p>;
  if (lib.kind === "error") return <p role="alert">Could not load the library: {lib.message}</p>;
  if (lib.library.folder === null) return <p>No music yet: choose a folder.</p>;
  const sortButton = (key: Key, label: string) => (
    <button
      key={key}
      type="button"
      className={s.sort}
      onClick={() => setSort((o) => ({ key, asc: o.key === key ? !o.asc : true }))}
    >
      {label}
      {sort.key === key ? (sort.asc ? " ▲" : " ▼") : ""}
    </button>
  );
  return (
    <div className={s.page}>
      {open && <Inspect track={open} onClose={() => setOpen(null)} />}
      <div className={s.bar}>
        <input
          className={s.search}
          placeholder="Search title, artist or file"
          aria-label="Search the library"
          value={q}
          onChange={(e) => setQ(e.target.value)}
        />
        <KeyNotationSetting />
        <span className={s.muted}>
          {countLine(
            rows.length,
            tracks.length,
            status?.pending ?? null,
            status?.state === "analysing" || (status?.pending ?? 0) > 0,
          )}
        </span>
      </div>
      <div className={s.head}>
        <span />
        <span className={s.headSong}>
          {sortButton("name", "Song")}
          {sortButton("artist", "Artist")}
        </span>
        <span className={s.headPlain}>Shape</span>
        {COLUMNS.filter((c) => c.key !== "name" && c.key !== "artist").map((c) =>
          sortButton(c.key, c.label),
        )}
        <span className={s.headPlain}>Mixing</span>
        <span className={s.headPlain}>Stems</span>
        <span />
      </div>
      <div ref={box} className={s.list} onScroll={(e) => setScroll(e.currentTarget.scrollTop)}>
        <ul aria-label="Songs" className={s.ul} style={{ height: rows.length * ROW_PX }}>
          {inView.map((t, k) => {
            const d = details.get(t.id);
            return (
              <li
                key={t.id}
                className={s.row}
                style={{ transform: `translateY(${(first + k) * ROW_PX}px)` }}
              >
                <Artwork id={t.id} art={false} size="32px" />
                <span className={s.songCell}>
                  <button type="button" className={s.name} onClick={() => setOpen(t)}>
                    {trackLabel(t)}
                  </button>
                  <span className={s.artist}>{t.artist ?? "—"}</span>
                </span>
                <MiniStrip detail={d} />
                <span className={s.num}>{fixed(t.bpm, 1)}</span>
                <span className={s.num}>{keyText(t, notation)}</span>
                <span className={s.num}>{fixed(t.energy, 2)}</span>
                <span className={s.num}>{mss(t.duration_s)}</span>
                <span className={s.muted}>{CAPABILITY[t.capability]}</span>
                <span className={s.muted}>{d ? (d.stems ? "yes" : "no") : "—"}</span>
                <span className={s.actions}>
                  <Button
                    onClick={() => void next.send({ kind: "play_next", track: t.id })}
                    aria-label={`Play ${trackLabel(t)} next`}
                  >
                    Next
                  </Button>
                  <Button
                    onClick={() => void soon.send({ kind: "play_soon", track: t.id, within: null })}
                    aria-label={`Play ${trackLabel(t)} soon`}
                  >
                    Soon
                  </Button>
                </span>
              </li>
            );
          })}
        </ul>
      </div>
    </div>
  );
}
