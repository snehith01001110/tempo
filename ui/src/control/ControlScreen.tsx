// The control screen (HU-17, ADR 0030): on the Mac's own screen, mouse and keyboard, one page.
// What is heard, the transition running and its rating, what comes next and why, the
// shortlist to steer with, requests. Every press shows at once and answers in words.

import { useEffect, useMemo, useState } from "react";
import { shallowEqual, useClock, useStatus } from "../api/hooks.tsx";
import type { TemplateKind, TrackView, TransitionView } from "../api/types.gen.ts";
import { useCommand } from "../app/commands.ts";
import { useLibrary } from "../app/library.tsx";
import { Artwork } from "../design/Artwork.tsx";
import { countdown, minutes, trackLabel } from "../design/format.ts";
import { keyText, useKeyNotation } from "../design/keys.ts";
import { Badge, Button, ProgressBar } from "../design/primitives.tsx";
import { technique, where } from "../display/words.ts";
import { fixed, KeyHint, mss, PART_LABELS, PART_ORDER } from "../host/kit.tsx";
import { useTransitionDetail, useVisuals } from "../host/visuals.tsx";
import { RateCard } from "../screens/now/RateCard.tsx";
import { Overview } from "../waveform/Overview.tsx";
import s from "./control.module.css";
import { why } from "./why.ts";

/** Whether `el` takes typing (keys never act there). */
/** A field that takes typed keys: the show's keys rest while it has the focus. A slider (the
 * style) takes only arrows and Home, End and the page keys, so the letters still act. */
export const editing = (el: Element | null) =>
  (el instanceof HTMLInputElement && el.type !== "range") ||
  el instanceof HTMLTextAreaElement ||
  el instanceof HTMLSelectElement ||
  (el instanceof HTMLElement && el.isContentEditable);

const sameTransition = (a: TransitionView | null, b: TransitionView | null) =>
  a?.id === b?.id &&
  a?.recipe === b?.recipe &&
  a?.start_s === b?.start_s &&
  a?.template === b?.template &&
  a?.to.id === b?.to.id;

/** Keys: N not this one, S skip. Nothing fires while typing. */
export function useKeys(veto: () => void, skip: () => void) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || editing(document.activeElement)) return;
      if (e.key === "n" || e.key === "N") veto();
      else if (e.key === "s" || e.key === "S") skip();
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [veto, skip]);
}

function NowStrip({ nextExit }: { nextExit: number | null }) {
  const playing = useStatus((st) => st.status?.playing ?? null, shallowEqual);
  const health = useStatus((st) => st.status?.metrics.xruns ?? 0);
  const connection = useStatus((st) => st.connection);
  const { position_s } = useClock();
  const notation = useKeyNotation();
  const skip = useCommand("Skip");
  const ids = useMemo(() => (playing ? [playing.track.id] : []), [playing]);
  const visuals = useVisuals(ids);
  if (!playing) return <section className={s.strip} aria-label="Now playing" />;
  const d = visuals.details.get(playing.track.id);
  const ok = connection === "live" && health === 0;
  const known = position_s !== null && playing.duration_s !== null;
  return (
    <section className={s.strip} aria-label="Now playing">
      <Artwork
        id={playing.track.id}
        musicKey={d?.track}
        notation={notation}
        art={d?.art ?? false}
        size="44px"
      />
      <div className={s.stripTitle}>
        <h3 className={s.stripHeading}>{trackLabel(playing.track)}</h3>
        {playing.track.artist && <span className={s.muted}>{playing.track.artist}</span>}
      </div>
      <div className={s.stripOverview}>
        {d && (
          <Overview
            detail={d}
            position={position_s}
            exitS={nextExit}
            sections={false}
            height="32px"
          />
        )}
        {known ? (
          <ProgressBar
            label="Position in the track"
            value={position_s}
            max={playing.duration_s ?? 1}
            valueText={`${minutes(position_s)} of ${minutes(playing.duration_s)}`}
          />
        ) : (
          <span className={s.muted}>Starting: the transition into this track has begun.</span>
        )}
      </div>
      <span className={s.mono}>
        {mss(position_s)} / {mss(playing.duration_s)}
      </span>
      <span className={s.mono}>
        {fixed(d?.track.bpm == null ? null : d.track.bpm * (playing.rate ?? 1), 1)} BPM
      </span>
      <span className={s.mono}>{keyText(d?.track, notation)}</span>
      <a
        href="#/health"
        className={`${s.dot} ${ok ? s.dotOk : s.dotWarn}`}
        aria-label={ok ? "Health: fine" : "Health: look"}
      >
        ●
      </a>
      <Button
        variant="primary"
        size="large"
        pending={skip.pending}
        disabled={connection !== "live"}
        onClick={() => void skip.send({ kind: "skip" })}
        title="Ask the DJ to leave this track at the next good moment, within a minute; press again for sooner. During a transition, finish it sooner"
      >
        Skip
      </Button>
    </section>
  );
}

function Transition() {
  const transition = useStatus((st) => st.status?.transition ?? null, sameTransition);
  const { now_s } = useClock();
  return (
    <section className={s.card} aria-label="Transition">
      <h2 className={s.cardTitle}>Transition</h2>
      {transition ? (
        <div className={s.pickText}>
          <span>
            <Badge tone="ok">{technique(transition.template)}</Badge>
          </span>
          <span>
            {trackLabel(transition.from)} <span aria-hidden="true">→</span>
            <span className="visually-hidden"> into </span> {trackLabel(transition.to)}
          </span>
          <span className={s.muted}>
            {transition.from.name} is out{" "}
            {countdown(transition.outgoing_end_s, now_s ?? transition.outgoing_end_s)}
          </span>
        </div>
      ) : (
        <p className={s.muted}>None running.</p>
      )}
      <RateCard />
    </section>
  );
}

/** What comes next and why, the shortlist with Take, the technique; on the show's Next panel. */
/** `compact`: as the show's Next panel draws it (SH-06): flat, no Not this one or Technique
 * (they sit beside Skip), and each song also considered on one short row with Take 1 to 3. */
/**
 * A song's name in a narrow place: the title (up to two lines, then an ellipsis) over the
 * artist, the whole name in a tooltip. Read as one name: "Title, Artist".
 */
function Named({
  t,
  strong = false,
}: {
  t: Pick<TrackView, "name" | "title" | "artist">;
  strong?: boolean;
}) {
  const title = t.title?.trim() || t.name;
  const artist = t.artist?.trim();
  return (
    <span className={s.named} title={trackLabel(t)}>
      <span className={strong ? `${s.namedTitle} ${s.namedStrong}` : s.namedTitle}>{title}</span>
      {artist && <span className={s.namedArtist}>{artist}</span>}
    </span>
  );
}

export function NextCard({ compact = false }: { compact?: boolean } = {}) {
  const pending = useStatus((st) => st.status?.pending_skip ?? null, shallowEqual);
  const next = useStatus(
    (st) => st.status?.pending_skip?.transition ?? st.status?.upcoming[0] ?? null,
    sameTransition,
  );
  const { now_s } = useClock();
  const detail = useTransitionDetail(next?.id ?? null, next?.recipe ?? null);
  const notation = useKeyNotation();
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
  const live = useStatus((st) => st.connection === "live");
  if (!next) {
    return (
      <section className={compact ? `${s.card} ${s.flat}` : s.card} aria-label="Next">
        <h2 className={s.cardTitle}>Next</h2>
        <p className={s.muted}>Planning.</p>
      </section>
    );
  }
  const from = visuals.details.get(next.from.id);
  const to = visuals.details.get(next.to.id);
  const length = detail ? Math.round(detail.spec.length_beats / (from?.beats_per_bar ?? 4)) : null;
  const others = detail?.shortlist.filter((c) => !c.chosen) ?? [];
  const max = Math.max(...(detail?.shortlist.map((c) => c.cost) ?? [0]), 0.01);
  return (
    <section className={compact ? `${s.card} ${s.flat}` : s.card} aria-label="Next">
      <h2 className={s.cardTitle}>
        {pending ? (
          <Badge tone="warn">{pending.sooner ? "Skipping sooner" : "Skipping"}</Badge>
        ) : (
          "Next"
        )}{" "}
        <span className={s.mono}>in {mss(next.start_s - (now_s ?? next.start_s))}</span>
        {detail && (
          <span> · leaves {where(from, detail.spec.outgoing_s, detail.exit_point, false)}</span>
        )}
      </h2>
      <div className={s.pick}>
        <Artwork
          id={next.to.id}
          musicKey={to?.track}
          notation={notation}
          art={to?.art ?? false}
          size="56px"
        />
        <div className={s.pickText}>
          {compact ? (
            <Named t={next.to} strong />
          ) : (
            <strong className={s.pickTitle}>{trackLabel(next.to)}</strong>
          )}
          <span>
            {technique(next.template)}
            {length ? `, ${length} ${length === 1 ? "bar" : "bars"}` : ""}
          </span>
          {detail && <span className={s.muted}>why: {why(from, to, detail.parts)}</span>}
          {pending && !pending.sooner && (
            <span className={s.muted}>Press Skip again for sooner.</span>
          )}
        </div>
      </div>
      {/* The show has Not this one and Technique beside Skip (SH-06). */}
      {!compact && (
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
          <span className={s.muted}>
            Skip <KeyHint k="S" />
          </span>
        </div>
      )}
      {others.length > 0 && (
        <>
          <h3 className={s.subTitle}>Also considered</h3>
          <ol className={s.shortlist}>
            {others.map((c, k) => {
              const d = visuals.details.get(c.track);
              const named = names.get(c.track);
              const ranked = PART_ORDER.filter((k) => c.parts[k] > 0.001).sort(
                (a, b) => c.parts[b] - c.parts[a],
              );
              return (
                <li key={c.track} className={compact ? s.candidateCompact : s.candidate}>
                  {/* Its key, outside the button: the button's name stays "Take <song>". */}
                  {compact && (
                    <span aria-hidden="true">{k < 3 ? <KeyHint k={String(k + 1)} /> : null}</span>
                  )}
                  <Artwork
                    id={c.track}
                    musicKey={d?.track}
                    notation={notation}
                    art={d?.art ?? false}
                    size="32px"
                  />
                  {compact ? (
                    named ? (
                      <Named t={named} />
                    ) : (
                      <span className={s.candidateName}>{c.track.slice(0, 8)}</span>
                    )
                  ) : (
                    <span className={s.candidateName}>
                      {named ? trackLabel(named) : c.track.slice(0, 8)}
                    </span>
                  )}
                  <span
                    className={compact ? s.scoreCompact : s.mono}
                    title="Score (lower is better)"
                  >
                    {c.cost.toFixed(2)}
                  </span>
                  {!compact && (
                    <>
                      <span className={s.bar} aria-hidden="true">
                        <span style={{ width: `${(c.cost / max) * 100}%` }} />
                      </span>
                      <span className={s.muted}>
                        {ranked[0] ? `most: ${PART_LABELS[ranked[0]]}` : "—"}
                      </span>
                    </>
                  )}
                  <Button
                    onClick={() => void take.send({ kind: "take", track: c.track })}
                    pending={take.pending}
                    disabled={!live}
                    aria-label={`Take ${named ? trackLabel(named) : c.track.slice(0, 8)}`}
                    {...(compact ? { className: s.takeCompact } : {})}
                  >
                    Take
                  </Button>
                </li>
              );
            })}
          </ol>
        </>
      )}
    </section>
  );
}

/** Requests: search the library, play next or soon, and the queue. */
export function Requests({ compact = false }: { compact?: boolean } = {}) {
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
    <section className={compact ? `${s.card} ${s.flat}` : s.card} aria-label="Requests">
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
        <ul className={s.results} aria-label="Found">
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
          {requests.map((r) => (
            <li key={r.track.id} className={s.item}>
              <span>{trackLabel(r.track)}</span>{" "}
              <span className={s.muted}>
                {r.within === null
                  ? "next"
                  : `within ${r.within} ${r.within === 1 ? "track" : "tracks"}`}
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
      <span className={s.muted}>
        Keys: S skip · N not this one · G / B rate · 1–6 reasons · / search
      </span>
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
  const veto = useCommand("Not this one");
  const skip = useCommand("Skip");
  useKeys(
    () => void veto.send({ kind: "veto" }),
    () => void skip.send({ kind: "skip" }),
  );
  return (
    <div className={s.screen}>
      <NowStrip nextExit={detail?.spec.outgoing_s ?? null} />
      <div className={s.columns}>
        <NextCard />
        <div className={s.side}>
          <Transition />
          <Requests />
        </div>
      </div>
      <Foot />
    </div>
  );
}
