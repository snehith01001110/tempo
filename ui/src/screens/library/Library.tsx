// The library (HU-19): every playable song, searchable and sortable, quick at thousands of
// songs (only the rows in view are mounted). Play next or soon; open a song to see its shape,
// sections, mix points and, when it cannot be beat-matched, why, in plain words.

import { useEffect, useMemo, useRef, useState } from "react";
import type { LibraryTrack } from "../../api/types.gen.ts";
import { useCommand } from "../../app/commands.ts";
import { useLibrary } from "../../app/library.tsx";
import { Artwork } from "../../design/Artwork.tsx";
import { trackLabel } from "../../design/format.ts";
import { Button, Panel } from "../../design/primitives.tsx";
import { fixed, mss } from "../../host/kit.tsx";
import { useVisuals } from "../../host/visuals.tsx";
import { Overview } from "../../waveform/Overview.tsx";
import s from "./library.module.css";

/** Row height, px (the list positions rows by it). */
export const ROW_PX = 48;
/** Rows mounted beyond the visible ones, each side. */
const OVERSCAN = 8;

type Key = "name" | "artist" | "bpm" | "camelot" | "energy" | "duration_s";
const COLUMNS: { key: Key; label: string }[] = [
  { key: "name", label: "Song" },
  { key: "artist", label: "Artist" },
  { key: "bpm", label: "BPM" },
  { key: "camelot", label: "Key" },
  { key: "energy", label: "Energy" },
  { key: "duration_s", label: "Length" },
];

const CAPABILITY: Record<LibraryTrack["capability"], string> = {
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
  const visuals = useVisuals(useMemo(() => [track.id], [track.id]));
  const d = visuals.details.get(track.id);
  return (
    <Panel title={`Song: ${trackLabel(track)}`}>
      <div className={s.inspect}>
        <Artwork id={track.id} camelot={track.camelot} art={d?.art ?? false} size="96px" />
        <dl className={s.facts}>
          <dt>BPM</dt>
          <dd>{fixed(track.bpm, 1)}</dd>
          <dt>Key</dt>
          <dd>
            {track.key ?? "—"} {track.camelot ? `(${track.camelot})` : ""}
            {d?.key_confidence != null ? ` · ${Math.round(d.key_confidence * 100)} % sure` : ""}
          </dd>
          <dt>Length</dt>
          <dd>{mss(track.duration_s)}</dd>
          <dt>Loudness</dt>
          <dd>{d?.integrated_lufs != null ? `${d.integrated_lufs.toFixed(1)} LUFS` : "—"}</dd>
          <dt>Mixing</dt>
          <dd>{d?.limited_because ?? CAPABILITY[track.capability]}</dd>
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

export function Library() {
  const lib = useLibrary();
  const [q, setQ] = useState("");
  const [sort, setSort] = useState<{ key: Key; asc: boolean }>({ key: "name", asc: true });
  const [open, setOpen] = useState<LibraryTrack | null>(null);
  const [scroll, setScroll] = useState(0);
  const [height, setHeight] = useState(600);
  const box = useRef<HTMLDivElement>(null);
  const next = useCommand("Play next");
  const soon = useCommand("Play soon");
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
  if (lib.kind === "loading")
    return (
      <Panel title="Library">
        <p>Loading the library…</p>
      </Panel>
    );
  if (lib.kind === "error")
    return (
      <Panel title="Library">
        <p role="alert">Could not load the library: {lib.message}</p>
      </Panel>
    );
  if (lib.library.folder === null)
    return (
      <Panel title="Library">
        <p>No music yet: choose a folder.</p>
      </Panel>
    );
  return (
    <div className={s.page}>
      {open && <Inspect track={open} onClose={() => setOpen(null)} />}
      <Panel title="Library">
        <div className={s.bar}>
          <input
            className={s.search}
            placeholder="Search title, artist or file"
            aria-label="Search the library"
            value={q}
            onChange={(e) => setQ(e.target.value)}
          />
          <span className={s.muted}>
            {rows.length === tracks.length
              ? `${tracks.length} playable tracks`
              : `${rows.length} of ${tracks.length} playable tracks`}
          </span>
        </div>
        <div className={s.head}>
          <span />
          {COLUMNS.map((c) => (
            <button
              key={c.key}
              type="button"
              className={s.sort}
              onClick={() => setSort((o) => ({ key: c.key, asc: o.key === c.key ? !o.asc : true }))}
            >
              {c.label}
              {sort.key === c.key ? (sort.asc ? " ▲" : " ▼") : ""}
            </button>
          ))}
          <span />
        </div>
        <div ref={box} className={s.list} onScroll={(e) => setScroll(e.currentTarget.scrollTop)}>
          <ul aria-label="Songs" className={s.ul} style={{ height: rows.length * ROW_PX }}>
            {rows.slice(first, last).map((t, k) => (
              <li
                key={t.id}
                className={s.row}
                style={{ transform: `translateY(${(first + k) * ROW_PX}px)` }}
              >
                <Artwork id={t.id} camelot={t.camelot} art={false} size="32px" />
                <button type="button" className={s.name} onClick={() => setOpen(t)}>
                  {trackLabel(t)}
                </button>
                <span className={s.muted}>{t.artist ?? "—"}</span>
                <span className={s.num}>{fixed(t.bpm, 1)}</span>
                <span className={s.num}>{t.camelot ?? "—"}</span>
                <span className={s.num}>{fixed(t.energy, 2)}</span>
                <span className={s.num}>{mss(t.duration_s)}</span>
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
            ))}
          </ul>
        </div>
      </Panel>
    </div>
  );
}
