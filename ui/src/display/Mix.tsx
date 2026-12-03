// Mix (HU-14): both songs on one beat grid, the leaving one above; lane heights follow what
// the mixer lets through; the curves the technique moves; the predicted level with the
// measured output drawing its trail over it.

import type { TrackView, TransitionDetailView } from "../api/types.gen.ts";
import { trackLabel } from "../design/format.ts";
import { DEFAULT_KEY_NOTATION, keyText } from "../design/keys.ts";
import { fixed, signedPct } from "../host/kit.tsx";
import { DeckCanvas } from "../waveform/DeckCanvas.tsx";
import s from "./display.module.css";
import { transitionDecks, type Visuals } from "./model.ts";
import { LevelCurves, MoveCurves } from "./Reveal.tsx";
import { LaneLabels } from "./Solo.tsx";
import { causeLabel, technique } from "./words.ts";

export interface MixProps {
  visuals: Visuals;
  transition: TransitionDetailView;
  tracks: Map<string, TrackView>;
  time?: number;
  clock?: () => number;
  /** The measured output level so far: [output s, LUFS]. */
  measured?: Array<[number, number]>;
}

/** "bar 5 of 16" through the transition, from the outgoing song's beats. */
export function barOf(d: TransitionDetailView, t: number): [number, number] {
  const bpb = 4;
  const total = Math.max(1, Math.round(d.spec.length_beats / bpb));
  const span = Math.max(1e-3, d.outgoing_end_s - d.pivot_s);
  const k = Math.min(total, Math.max(1, Math.floor(((t - d.pivot_s) / span) * total) + 1));
  return [k, total];
}

export function Mix(p: MixProps) {
  const d = p.transition;
  const t = p.time ?? 0;
  const decks = transitionDecks(p.visuals, d);
  const [a, b] = [d.decks[0], d.decks[1]];
  const name = (id: string | undefined) => {
    const tr = id ? p.tracks.get(id) : undefined;
    return tr ? trackLabel(tr) : "—";
  };
  const stretch = (deck: typeof a) =>
    deck?.native_bpm && deck.played_bpm ? (deck.played_bpm / deck.native_bpm - 1) * 100 : null;
  const [bar, bars] = barOf(d, t);
  const cause = causeLabel(d.cause);
  const da = a ? p.visuals.details.get(a.track) : undefined;
  return (
    <div className={s.safe} style={{ gridTemplateRows: "auto minmax(0, 1fr) auto" }}>
      <div className={s.topRow}>
        <span className={s.state}>
          Mixing · {technique(d.template)} · bar {bar} of {bars}
          {cause && <span className={s.cause}>{cause}</span>}
        </span>
        <span className={s.facts}>
          <span>{fixed(b?.played_bpm ?? a?.played_bpm, 1)} BPM</span>
          <span>
            {keyText(da?.track, DEFAULT_KEY_NOTATION)} →{" "}
            {keyText(p.visuals.details.get(b?.track ?? "")?.track, DEFAULT_KEY_NOTATION)}
          </span>
        </span>
      </div>
      <div className={s.mixGrid}>
        <div className={s.deckHead}>
          <span>
            A <b>{name(a?.track)}</b>
          </span>
          <span>
            {fixed(a?.native_bpm, 1)} → {fixed(a?.played_bpm, 1)} BPM ({signedPct(stretch(a))})
          </span>
        </div>
        <div className={s.deckArea}>
          <LaneLabels detail={da ?? null} lanes={["low", "mid", "high", "low", "mid", "high"]} />
          <div className={s.waves}>
            <DeckCanvas
              decks={decks}
              seconds={16}
              label="Both songs on one beat grid"
              {...(p.clock ? { clock: p.clock } : { time: t })}
            />
          </div>
        </div>
        <div className={s.deckHead}>
          <span>
            B <b>{name(b?.track)}</b>
          </span>
          <span>
            {fixed(b?.native_bpm, 1)} → {fixed(b?.played_bpm, 1)} BPM ({signedPct(stretch(b))})
            {b && b.pitch_semitones !== 0
              ? ` · ${b.pitch_semitones > 0 ? "+" : ""}${b.pitch_semitones} st`
              : ""}
          </span>
        </div>
      </div>
      <div className={s.panels}>
        <MoveCurves d={d} now={t} />
        <LevelCurves d={d} now={t} {...(p.measured ? { measured: p.measured } : {})} />
      </div>
    </div>
  );
}
