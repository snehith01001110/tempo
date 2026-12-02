// The control screen (HU-17, ADR 0030): on the Mac's own screen, mouse and keyboard, one page.
// What is heard, what comes next and why, the shortlist to steer with, the rate card,
// requests. Every press shows at once and answers in words.

import { useEffect, useMemo, useState } from "react";
import { shallowEqual, useClock, useStatus } from "../api/hooks.tsx";
import type { TemplateKind, TrackView, TransitionView } from "../api/types.gen.ts";
import { useCommand } from "../app/commands.ts";
import { useLibrary } from "../app/library.tsx";
import { Artwork } from "../design/Artwork.tsx";
import { trackLabel } from "../design/format.ts";
import { Button } from "../design/primitives.tsx";
import { technique, where } from "../display/words.ts";
import { fixed, KeyHint, mss, PART_LABELS, PART_ORDER } from "../host/kit.tsx";
import { useTransitionDetail, useVisuals } from "../host/visuals.tsx";
import { RateCard } from "../screens/now/RateCard.tsx";
import { Overview } from "../waveform/Overview.tsx";
import s from "./control.module.css";
import { why } from "./why.ts";

const editing = (el: Element | null) =>
  el instanceof HTMLInputElement ||
  el instanceof HTMLTextAreaElement ||
  el instanceof HTMLSelectElement ||
  (el instanceof HTMLElement && el.isContentEditable);

const sameTransition = (a: TransitionView | null, b: TransitionView | null) =>
  a?.id === b?.id && a?.recipe === b?.recipe && a?.start_s === b?.start_s;

function NowStrip({ nextExit }: { nextExit: number | null }) {
  const playing = useStatus((st) => st.status?.playing ?? null, shallowEqual);
  const health = useStatus((st) => st.status?.metrics.xruns ?? 0);
  const connection = useStatus((st) => st.connection);
  const { position_s } = useClock();
  const ids = useMemo(() => (playing ? [playing.track.id] : []), [playing]);
  const visuals = useVisuals(ids);
  if (!playing) return <section className={s.strip} aria-label="Now playing" />;
  const d = visuals.details.get(playing.track.id);
  const ok = connection === "live" && health === 0;
  return (
    <section className={s.strip} aria-label="Now playing">
      <Artwork
        id={playing.track.id}
        camelot={d?.track.camelot ?? null}
        art={d?.art ?? false}
        size="44px"
      />
      <div className={s.stripTitle}>
        <strong>{trackLabel(playing.track)}</strong>
        {playing.track.artist && <span className={s.muted}>{playing.track.artist}</span>}
      </div>
      <div className={s.stripOverview}>
        {d && (
          <Overview
            detail={d}
            position={position_s}
            exitS={nextExit}
            sections={false}
            height="36px"
          />
        )}
      </div>
      <span className={s.mono}>
        {mss(position_s)} / {mss(playing.duration_s)}
      </span>
      <span className={s.mono}>
        {fixed(d?.track.bpm == null ? null : d.track.bpm * (playing.rate ?? 1), 1)} BPM
      </span>
      <span className={s.mono}>{d?.track.camelot ?? "—"}</span>
      <a
        href="#/health"
        className={`${s.dot} ${ok ? s.dotOk : s.dotWarn}`}
        aria-label={ok ? "Health: fine" : "Health: look"}
      >
        ●
      </a>
    </section>
  );
}

function NextCard() {
  const next = useStatus(
    (st) => st.status?.pending_skip?.transition ?? st.status?.upcoming[0] ?? null,
    sameTransition,
  );
  const current = useStatus((st) => st.status?.playing?.track ?? null, shallowEqual);
  const { now_s } = useClock();
  const detail = useTransitionDetail(next?.id ?? null, next?.recipe ?? null);
  const library = useLibrary();
  const names = useMemo(() => {
    const m = new Map<string, TrackView>();
    if (library.kind === "ready") for (const t of library.library.tracks) m.set(t.id, t);
    return m;
  }, [library]);
  const ids = useMemo(
    () => [
      ...(detail?.shortlist.map((c) => c.track) ?? []),
      ...(next ? [next.from.id, next.to.id] : []),
    ],
    [detail, next],
  );
  const visuals = useVisuals(ids);
  const take = useCommand("Take");
  const veto = useCommand("Not this one");
  const tech = useCommand("Technique");
  const skip = useCommand("Skip");
  const connection = useStatus((st) => st.connection);
  const live = connection === "live";

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || editing(document.activeElement)) return;
      if (e.key === "n" || e.key === "N") void veto.send({ kind: "veto" });
      else if (e.key === "s" || e.key === "S") void skip.send({ kind: "skip" });
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [veto, skip]);

  if (!next) {
    return (
      <section className={s.card} aria-label="Next">
        <h2 className={s.cardTitle}>Next</h2>
        <p className={s.muted}>Planning.</p>
        <Button
          onClick={() => void skip.send({ kind: "skip" })}
          pending={skip.pending}
          disabled={!live}
        >
          Skip <KeyHint k="S" />
        </Button>
      </section>
    );
  }
  const from = visuals.details.get(next.from.id);
  const to = visuals.details.get(next.to.id);
  const length = detail ? Math.round(detail.spec.length_beats / (from?.beats_per_bar ?? 4)) : null;
  const others = detail?.shortlist.filter((c) => !c.chosen) ?? [];
  const max = Math.max(...(detail?.shortlist.map((c) => c.cost) ?? [0]), 0.01);
  return (
    <section className={s.card} aria-label="Next">
      <h2 className={s.cardTitle}>
        Next <span className={s.mono}>in {mss(next.start_s - (now_s ?? next.start_s))}</span>
        {detail && (
          <span className={s.muted}>
            {" "}
            · leaves {where(from, detail.spec.outgoing_s, detail.exit_point, false)}
          </span>
        )}
      </h2>
      <div className={s.pick}>
        <Artwork
          id={next.to.id}
          camelot={to?.track.camelot ?? null}
          art={to?.art ?? false}
          size="56px"
        />
        <div className={s.pickText}>
          <strong className={s.pickTitle}>{trackLabel(next.to)}</strong>
          <span>
            {technique(next.template)}
            {length ? `, ${length} ${length === 1 ? "bar" : "bars"}` : ""}
          </span>
          {detail && <span className={s.muted}>why: {why(from, to, detail.parts)}</span>}
        </div>
      </div>
      <div className={s.actions}>
        <Button
          onClick={() => void veto.send({ kind: "veto" })}
          pending={veto.pending}
          disabled={!live}
        >
          Not this one <KeyHint k="N" />
        </Button>
        <label className={s.select}>
          <span className="visually-hidden">Technique</span>
          <select
            value=""
            disabled={!live || !detail || detail.techniques.length === 0}
            onChange={(e) => {
              const v = e.target.value as TemplateKind;
              if (v) void tech.send({ kind: "technique", template: v });
            }}
          >
            <option value="">Technique…</option>
            {detail?.techniques.map((t) => (
              <option key={t.template} value={t.template}>
                {technique(t.template)} · {t.cost.toFixed(2)}
              </option>
            ))}
          </select>
        </label>
        <Button
          variant="primary"
          onClick={() => void skip.send({ kind: "skip" })}
          pending={skip.pending}
          disabled={!live}
        >
          Skip <KeyHint k="S" />
        </Button>
      </div>
      {others.length > 0 && (
        <>
          <h3 className={s.subTitle}>Also considered</h3>
          <ol className={s.shortlist}>
            {others.map((c) => {
              const d = visuals.details.get(c.track);
              const named = names.get(c.track);
              const ranked = PART_ORDER.filter((k) => c.parts[k] > 0.001).sort(
                (a, b) => c.parts[b] - c.parts[a],
              );
              return (
                <li key={c.track} className={s.candidate}>
                  <Artwork
                    id={c.track}
                    camelot={d?.track.camelot ?? null}
                    art={d?.art ?? false}
                    size="32px"
                  />
                  <span className={s.candidateName}>
                    {named ? trackLabel(named) : c.track.slice(0, 8)}
                  </span>
                  <span className={s.mono}>{c.cost.toFixed(2)}</span>
                  <span className={s.bar} aria-hidden="true">
                    <span style={{ width: `${(c.cost / max) * 100}%` }} />
                  </span>
                  <span className={s.muted}>
                    {ranked[0] ? `most: ${PART_LABELS[ranked[0]]}` : "—"}
                  </span>
                  <Button
                    onClick={() => void take.send({ kind: "take", track: c.track })}
                    pending={take.pending}
                    disabled={!live}
                  >
                    Take
                  </Button>
                </li>
              );
            })}
          </ol>
        </>
      )}
      {current && <span className="visually-hidden">Now {trackLabel(current)}</span>}
    </section>
  );
}

function Requests() {
  const requests = useStatus((st) => st.status?.requests ?? [], shallowEqual);
  const library = useLibrary();
  const [q, setQ] = useState("");
  const next = useCommand("Play next");
  const soon = useCommand("Play soon");
  const found = useMemo(() => {
    if (library.kind !== "ready" || q.trim().length < 2) return [];
    const needle = q.toLowerCase();
    return library.library.tracks
      .filter((t) => [t.name, t.title, t.artist].some((x) => x?.toLowerCase().includes(needle)))
      .slice(0, 6);
  }, [library, q]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "/" || editing(document.activeElement)) return;
      e.preventDefault();
      document.getElementById("request-search")?.focus();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  return (
    <section className={s.card} aria-label="Requests">
      <h2 className={s.cardTitle}>Requests</h2>
      <input
        id="request-search"
        className={s.search}
        placeholder="Search the library  /"
        value={q}
        onChange={(e) => setQ(e.target.value)}
        aria-label="Search the library"
      />
      {found.length > 0 && (
        <ul className={s.results}>
          {found.map((t) => (
            <li key={t.id}>
              <span className={s.candidateName}>{trackLabel(t)}</span>
              <Button onClick={() => void next.send({ kind: "play_next", track: t.id })}>
                Next
              </Button>
              <Button
                onClick={() => void soon.send({ kind: "play_soon", track: t.id, within: null })}
              >
                Soon
              </Button>
            </li>
          ))}
        </ul>
      )}
      {requests.length === 0 ? (
        <p className={s.muted}>None pending.</p>
      ) : (
        <ol className={s.queue}>
          {requests.map((r, i) => (
            <li key={r.track.id}>
              <span className={s.mono}>{i + 1}</span> {trackLabel(r.track)}{" "}
              <span className={s.muted}>
                {r.within === null ? "next" : `within ${r.within} songs`}
              </span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

function Foot() {
  const f = useStatus((st) => st.status?.feedback ?? null, shallowEqual);
  return (
    <footer className={s.foot}>
      <span className={s.muted}>Display: open it with the button in the header</span>
      {f && (
        <span className={s.mono}>
          rated {f.set_rated} of {f.set_played}
        </span>
      )}
    </footer>
  );
}

export function ControlScreen() {
  const next = useStatus((st) => st.status?.upcoming[0] ?? null, sameTransition);
  const detail = useTransitionDetail(next?.id ?? null, next?.recipe ?? null);
  return (
    <div className={s.screen}>
      <NowStrip nextExit={detail?.spec.outgoing_s ?? null} />
      <div className={s.columns}>
        <NextCard />
        <div className={s.side}>
          <section className={s.card} aria-label="Rate">
            <RateCard />
            <RateIdle />
          </section>
          <Requests />
        </div>
      </div>
      <Foot />
    </div>
  );
}

/** What the rate slot says when nothing can be rated. */
function RateIdle() {
  const open = useStatus(
    (st) =>
      (st.status?.transition?.rateable_until_s ??
        st.status?.last_transition?.rateable_until_s ??
        null) !== null,
  );
  return open ? null : <p className={s.muted}>Rating opens when the next transition starts.</p>;
}
