// The inspector (SH-07, `docs/m10/4-show.md` section 2.7): detail on demand. A panel slides in
// from the right, 40 % of the width, over the show, which keeps running beside it. For the
// next transition (by default) or any past one: why this song (the shortlist, each score by
// part, Take beside each for the next one); how they line up (both songs on one grid through
// their warps, the tempos, the pitch shift, where it leaves and enters); what the hands do (the
// curves the technique moves, with now); what was expected and what happened (the numbers
// against their limits, predicted and measured; "auditioned" joins them with TX-04); and the
// technique's intent in a sentence. M9's pieces (`Reveal.tsx`: MoveCurves, LevelCurves; the
// waveform's DeckCanvas) restyled, not rewritten.

import { memo, useEffect, useId, useMemo, useRef } from "react";
import type { Cause, TemplateKind, TrackView, TransitionDetailView } from "../api/types.gen.ts";
import { trackLabel } from "../design/format.ts";
import { Button } from "../design/primitives.tsx";
import { transitionDecks, type Visuals } from "../display/model.ts";
import { MoveCurves } from "../display/Reveal.tsx";
import { technique, where } from "../display/words.ts";
import { fixed, KeyHint, PartsBar, signedPct } from "../host/kit.tsx";
import { DeckCanvas } from "../waveform/DeckCanvas.tsx";
import s from "./show.module.css";

/** Each technique's musical intent, in one sentence (from its doc comment in `dj-core`). */
export const INTENT: Record<TemplateKind, string> = {
  blend_bass_swap:
    "The long blend of beat-matched dance music: both songs play together and the bass swaps from one to the other on a phrase, so only one bassline ever plays.",
  quick_blend:
    "A short beat-matched blend when there is no room for a long one: the old song is swept out with a rising high-pass while the new one lands on its phrase.",
  tempo_ramp_blend:
    "A beat-matched blend across a bigger tempo gap: the tempo moves gradually before, during and after the overlap, so each song plays at its own speed outside it.",
  echo_out:
    "Works for any pair: the old song's last phrase feeds an echo and stops on a phrase, and the new song drops on its one while the echo fades.",
  filter_fade:
    "A filter sweep carries one song out while the other comes in across a passage without beats, so mismatched beats never play together.",
  cut_on_one:
    "A clean edit on a phrase: the old song stops and the new one starts on its one, the classic way to switch genre.",
  plain_crossfade:
    "A crossfade without beat alignment: the fallback when the analysis is missing or not trusted.",
};

const CAUSE: Record<Cause, string> = {
  planned: "The DJ's own choice.",
  skip: "A skip: the DJ left the song at the next good moment.",
  sooner: "A skip, sooner: the DJ left the song within two bars.",
  request: "A request: the song asked for, so no other was compared.",
  nudge: "Your pick: the song taken from the shortlist.",
  dead_air: "The dead-air guard stepped in.",
};

export interface InspectorProps {
  /** The transition, or null while it loads. */
  detail: TransitionDetailView | null;
  visuals: Visuals;
  /** Names by track id. */
  names: Map<string, TrackView>;
  /** Output time now (the dot on the curves, the grid's playhead), s. */
  now: number;
  /** It is the next transition: Take is offered for the songs also considered. */
  next: boolean;
  onTake?: (track: string) => void;
  /** Take is not possible now (the engine is not live). */
  takeDisabled?: boolean;
  onClose: () => void;
  /** Songs and waveforms loaded so far (`visuals` is filled in place as they arrive). */
  loaded?: number;
}

function Part({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className={s.inspectPart} aria-label={title}>
      <h3 className={s.inspectTitle}>{title}</h3>
      {children}
    </section>
  );
}

function WhyThisSong({ p, d }: { p: InspectorProps; d: TransitionDetailView }) {
  const list = d.shortlist;
  const max = Math.max(...list.map((c) => c.cost), 0.01);
  const name = (id: string) => {
    const t = p.names.get(id) ?? p.visuals.details.get(id)?.track;
    return t ? trackLabel(t) : id.slice(0, 8);
  };
  return (
    <Part title="Why this song">
      {list.length === 0 ? (
        <p className={s.muted}>{CAUSE[d.cause]}</p>
      ) : (
        <>
          <p className={s.muted}>
            Each song's score, by part. Lower is better.
            {(d.chosen_rank ?? 0) > 0 && " Chosen for what follows: its path ahead is cheaper."}
          </p>
          <ol className={s.candidates}>
            {list.map((c) => (
              <li key={c.track} className={s.candidate} data-chosen={c.chosen}>
                <span className={s.candidateName}>
                  {name(c.track)}
                  {c.chosen && <span className={s.muted}> · chosen</span>}
                </span>
                <span className={s.mono}>{c.cost.toFixed(2)}</span>
                {p.next && !c.chosen && p.onTake ? (
                  <Button
                    disabled={p.takeDisabled ?? false}
                    onClick={() => p.onTake?.(c.track)}
                    aria-label={`Take ${name(c.track)}`}
                  >
                    Take
                  </Button>
                ) : (
                  <span />
                )}
                <span className={s.candidateBar}>
                  <PartsBar parts={c.parts} max={max} />
                </span>
              </li>
            ))}
          </ol>
        </>
      )}
    </Part>
  );
}

function LineUp({ p, d }: { p: InspectorProps; d: TransitionDetailView }) {
  // biome-ignore lint/correctness/useExhaustiveDependencies: `loaded` says the visuals grew
  const decks = useMemo(() => transitionDecks(p.visuals, d), [p.visuals, d, p.loaded]);
  const [a, b] = [d.decks[0], d.decks[1]];
  const out = p.visuals.details.get(d.from);
  const inc = p.visuals.details.get(d.to);
  const stretch = (deck: typeof a) =>
    deck?.native_bpm && deck.played_bpm ? (deck.played_bpm / deck.native_bpm - 1) * 100 : null;
  // Inside the transition, now; otherwise its pivot, so the overlap is in view.
  const t = p.now >= d.start_s - 4 && p.now <= d.end_s + 4 ? p.now : d.pivot_s;
  const bpb = out?.beats_per_bar ?? 4;
  return (
    <Part title="How they line up">
      <div className={s.lineUp}>
        <DeckCanvas
          decks={decks}
          seconds={16}
          playhead={0.5}
          time={t}
          label="Both songs on one beat grid, the leaving one above"
        />
      </div>
      <dl className={s.inspectFacts}>
        <dt>Leaves</dt>
        <dd>
          {out ? trackLabel(out.track) : "—"} at{" "}
          {where(out, d.spec.outgoing_s, d.exit_point, false) || "—"}
        </dd>
        <dt>Enters</dt>
        <dd>
          {inc ? trackLabel(inc.track) : "—"} at{" "}
          {where(inc, d.spec.incoming_s, d.entry_point, true) || "—"}
        </dd>
        <dt>Tempo, leaving</dt>
        <dd className={s.mono}>
          {fixed(a?.native_bpm, 1)} → {fixed(a?.played_bpm, 1)} BPM ({signedPct(stretch(a))})
        </dd>
        <dt>Tempo, entering</dt>
        <dd className={s.mono}>
          {fixed(b?.native_bpm, 1)} → {fixed(b?.played_bpm, 1)} BPM ({signedPct(stretch(b))})
        </dd>
        <dt>Pitch</dt>
        <dd className={s.mono}>
          {d.spec.pitch_shift_semitones === 0
            ? "as recorded"
            : `${d.spec.pitch_shift_semitones > 0 ? "+" : "−"}${Math.abs(d.spec.pitch_shift_semitones)} st`}
        </dd>
        <dt>Length</dt>
        <dd className={s.mono}>
          {Math.max(1, Math.round(d.spec.length_beats / bpb))} bars ·{" "}
          {fixed(d.end_s - d.start_s, 1)} s
        </dd>
      </dl>
    </Part>
  );
}

/** One row of the scorecard: predicted and measured against the limit. */
interface Row {
  label: string;
  predicted: string;
  measured: string;
  limit: string;
}

export function scoreRows(d: TransitionDetailView): Row[] {
  const pr = d.prediction;
  const m = d.measured;
  return [
    {
      label: "Level dip",
      predicted: pr ? `${pr.hole_lu.toFixed(1)} LU` : "—",
      measured: m ? `${m.hole_lu.toFixed(1)} LU` : "—",
      limit: pr ? `${pr.hole_limit_lu.toFixed(1)} LU` : "—",
    },
    {
      label: "Level jump",
      predicted: pr ? `${pr.jump_db.toFixed(1)} dB` : "—",
      measured: m ? `${m.jump_db.toFixed(1)} dB` : "—",
      limit: pr ? `${pr.jump_limit_db.toFixed(1)} dB` : "—",
    },
    {
      label: "Beats apart",
      predicted: "—",
      measured: m?.beat_median_ms == null ? "—" : `${m.beat_median_ms.toFixed(0)} ms`,
      limit: "—",
    },
  ];
}

function Expected({ d }: { d: TransitionDetailView }) {
  const m = d.measured;
  return (
    <Part title="What was expected, and what happened">
      <table className={s.score}>
        <thead>
          <tr>
            <th scope="col">
              <span className="visually-hidden">Number</span>
            </th>
            <th scope="col">Predicted</th>
            <th scope="col">Measured</th>
            <th scope="col">Limit</th>
          </tr>
        </thead>
        <tbody>
          {scoreRows(d).map((r) => (
            <tr key={r.label}>
              <th scope="row">{r.label}</th>
              <td>{r.predicted}</td>
              <td>{r.measured}</td>
              <td>{r.limit}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className={m && !m.passed ? s.miss : s.muted}>
        {m === null
          ? d.end_s > 0 && d.measured === null
            ? "Not measured yet: it is measured after it has played."
            : "—"
          : m.passed
            ? "Every gate met."
            : `Missed: ${m.failures.join("; ")}.`}
      </p>
    </Part>
  );
}

/** Drawn again only when what it shows changes (the live console's clock ticks often). */
export const Inspector = memo(InspectorPanel);

function InspectorPanel(p: InspectorProps) {
  const title = useId();
  const box = useRef<HTMLElement>(null);
  // The focus goes into the panel when it opens and back when it closes.
  useEffect(() => {
    const back = document.activeElement as HTMLElement | null;
    box.current?.focus();
    return () => {
      if (back && back !== document.body && document.contains(back)) back.focus?.();
    };
  }, []);
  const d = p.detail;
  const name = (id: string) => {
    const t = p.names.get(id) ?? p.visuals.details.get(id)?.track;
    return t ? trackLabel(t) : "—";
  };
  return (
    <aside
      ref={box}
      className={s.inspector}
      aria-labelledby={title}
      tabIndex={-1}
      data-inspector={d?.id ?? ""}
    >
      <header className={s.inspectHead}>
        <h2 id={title} className={s.inspectHeading}>
          {d ? `${name(d.from)} → ${name(d.to)}` : "Inspector"}
        </h2>
        <Button onClick={p.onClose} title="Back to the show">
          Close <KeyHint k="I" />
        </Button>
      </header>
      <div className={s.inspectBody}>
        {!d ? (
          <p className={s.muted}>{p.next ? "Planning the next transition…" : "Loading…"}</p>
        ) : (
          <>
            <p className={s.inspectLead}>
              {technique(d.template)} · {p.next ? "next" : d.end_s <= p.now ? "played" : "now"}
            </p>
            <WhyThisSong p={p} d={d} />
            <LineUp p={p} d={d} />
            <Part title="What the hands do">
              <div className={s.hands}>
                <MoveCurves d={d} now={p.now} />
              </div>
            </Part>
            <Expected d={d} />
            <Part title="The technique">
              <p>
                <b>{technique(d.template)}.</b> {INTENT[d.template]}
              </p>
            </Part>
          </>
        )}
      </div>
    </aside>
  );
}
