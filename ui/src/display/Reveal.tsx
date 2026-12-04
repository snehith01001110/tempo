// Reveal (HU-15): the real decision played back in steps before the mix. Candidates (the
// shortlist with its real scores), Lock (the pick), Align (the incoming song slides from its
// own tempo onto the beat grid), Plan (the technique, its curves, the predicted level), Hold
// (a countdown in bars). Every number is the planner's; only the timing is staged.

import type { TrackView, TransitionDetailView } from "../api/types.gen.ts";
import { Artwork } from "../design/Artwork.tsx";
import { trackLabel } from "../design/format.ts";
import { DEFAULT_KEY_NOTATION, keyText } from "../design/keys.ts";
import { fixed, mss, PartsBar, Readout, signedPct } from "../host/kit.tsx";
import { DeckCanvas } from "../waveform/DeckCanvas.tsx";
import { laneAt } from "../waveform/data.ts";
import { Curves } from "./Curves.tsx";
import s from "./display.module.css";
import { aligning, soloDeck, type Visuals } from "./model.ts";
import { LaneLabels } from "./Solo.tsx";
import { causeLabel, technique, where } from "./words.ts";

export type RevealStep = "candidates" | "lock" | "align" | "plan" | "hold";

export interface RevealProps {
  visuals: Visuals;
  transition: TransitionDetailView;
  /** Names of tracks by id. */
  tracks: Map<string, TrackView>;
  step: RevealStep;
  /** 0..1 through the step. */
  progress: number;
  /** Output time drawn, and the outgoing song's position then. */
  time: number;
  outgoingPosition: number;
  /** Seconds to the transition's start. */
  startsIn: number;
}

function Candidates({ p, locked }: { p: RevealProps; locked: boolean }) {
  const list = p.transition.shortlist.slice(0, 6);
  const max = Math.max(...list.map((c) => c.cost), 0.01);
  return (
    <div>
      <div className={s.tiles}>
        {list.map((c) => {
          const d = p.visuals.details.get(c.track);
          const name = p.tracks.get(c.track);
          return (
            <div
              key={c.track}
              className={`${s.tile} ${locked && c.chosen ? s.tileChosen : ""} ${locked && !c.chosen ? s.tileFaded : ""}`}
            >
              <Artwork id={c.track} musicKey={d?.track} art={d?.art ?? false} size="9vh" />
              <div className={s.tileTitle}>{name ? trackLabel(name) : c.track.slice(0, 8)}</div>
              <div className={s.tileFacts}>
                {fixed(d?.track.bpm, 1)} BPM · {keyText(d?.track, DEFAULT_KEY_NOTATION)} ·{" "}
                {technique(c.template)}
              </div>
              <div className={s.score}>{c.cost.toFixed(2)}</div>
              <PartsBar parts={c.parts} max={max} />
            </div>
          );
        })}
      </div>
      <p className={s.note}>
        Score: lower is better.
        {locked &&
          (p.transition.chosen_rank ?? 0) > 0 &&
          " Chosen for what follows: its path ahead is cheaper."}
      </p>
    </div>
  );
}

function Align({ p, k }: { p: RevealProps; k: number }) {
  const d = p.transition;
  const out = p.visuals.details.get(d.from);
  const inc = p.visuals.details.get(d.to);
  const a = soloDeck(p.visuals, d.from, p.time, p.outgoingPosition, 1);
  const b = aligning(p.visuals, d, k);
  const deckA = d.decks[0];
  const deckB = d.decks[1];
  const stretch =
    deckB?.native_bpm && deckB.played_bpm ? (deckB.played_bpm / deckB.native_bpm - 1) * 100 : null;
  // Draw at the pivot so the overlap is in view; the playhead marks it.
  const t = d.pivot_s;
  return (
    <div className={s.mixGrid}>
      <div className={s.deckHead}>
        <span>
          <b>{out ? trackLabel(out.track) : "—"}</b> leaves at{" "}
          {where(out, d.spec.outgoing_s, d.exit_point, false)}
        </span>
        <span>{fixed(deckA?.native_bpm, 1)} BPM</span>
      </div>
      <div className={s.deckArea}>
        <LaneLabels
          detail={out ?? null}
          {...(b ? { lanes: ["low", "mid", "high", "low", "mid", "high"] } : {})}
        />
        <div className={s.waves}>
          <DeckCanvas decks={b ? [a, b] : [a]} seconds={16} playhead={0.4} time={t} />
        </div>
      </div>
      <div className={s.deckHead}>
        <span>
          <b>{inc ? trackLabel(inc.track) : "—"}</b> enters at{" "}
          {where(inc, d.spec.incoming_s, d.entry_point, true)}
        </span>
        <span>
          {fixed(deckB?.native_bpm, 1)} → {fixed(deckB?.played_bpm, 1)} BPM ({signedPct(stretch)})
          {deckB && deckB.pitch_semitones !== 0
            ? ` · ${deckB.pitch_semitones > 0 ? "+" : ""}${deckB.pitch_semitones} st`
            : ""}
        </span>
      </div>
    </div>
  );
}

/** The mixer's curves for a transition: each moving lane of each deck over its overlap. */
export function MoveCurves({ d, now }: { d: TransitionDetailView; now?: number }) {
  // At least 16 s around the pivot, so a short technique still reads.
  const from = Math.min(d.start_s - 2, d.pivot_s - 8);
  const to = Math.max(d.end_s + 2, d.outgoing_end_s + 2, d.pivot_s + 8);
  const moving = d.decks.flatMap((deck, k) =>
    deck.lanes
      .filter((l) => ["gain", "eq_low", "eq_mid", "eq_high", "echo_send"].includes(l.param))
      .filter((l) => new Set(l.points.map(([, v]) => v.toFixed(3))).size > 1)
      .map((l) => ({
        // A clip the transition added (EN-02) says what it is: "B voice fader", "B tease fader".
        label: `${deck.track === d.from ? "A" : "B"}${k > 1 ? ` ${deck.role === "acapella" ? "voice" : deck.role}` : ""} ${l.param.replace("eq_", "").replace("gain", "fader").replace("echo_send", "echo")}`,
        // Held at its value at both edges, so a lane set long before the window still shows.
        points: [
          [from, laneAt(l.points, from, 1)] as [number, number],
          ...l.points.filter(([t]) => t > from && t < to),
          [to, laneAt(l.points, to, 1)] as [number, number],
        ],
        colour:
          l.param === "eq_low"
            ? "var(--lane-bass)"
            : l.param === "eq_high"
              ? "var(--lane-drums)"
              : l.param === "eq_mid"
                ? "var(--lane-other)"
                : "var(--color-text)",
        dashed: k === 1,
      })),
  );
  return (
    <div className={s.panel}>
      <span className={s.panelTitle}>The mixer · A solid, B dashed</span>
      <Curves
        series={moving}
        from={from}
        to={to}
        min={0}
        max={1.05}
        {...(now === undefined ? {} : { now })}
      />
      <span className={s.legend}>
        {moving.map((m) => (
          <span key={m.label} style={{ color: m.colour }}>
            {m.label}
          </span>
        ))}
      </span>
    </div>
  );
}

/** The predicted level, with the measured one over it when given. */
export function LevelCurves({
  d,
  now,
  measured,
}: {
  d: TransitionDetailView;
  now?: number;
  measured?: Array<[number, number]>;
}) {
  const pr = d.prediction;
  if (!pr)
    return (
      <div className={s.panel}>
        <span className={s.panelTitle}>Level</span>
        <span>—</span>
      </div>
    );
  const pts = (v: number[]) => v.map((x, i) => [pr.start_s + i * pr.step_s, x] as [number, number]);
  const mix = pts(pr.mix_lufs);
  const top = Math.ceil((Math.max(...pr.mix_lufs) + 3) / 3) * 3;
  const series = [
    { label: "predicted", points: mix, colour: "var(--color-text-muted)", dashed: true },
    ...(measured ? [{ label: "measured", points: measured, colour: "var(--color-text)" }] : []),
  ];
  return (
    <div className={s.panel}>
      <span className={s.panelTitle}>Level · predicted ─ ─ {measured ? "· measured ──" : ""}</span>
      <Curves
        series={series}
        from={pr.start_s}
        to={pr.start_s + pr.mix_lufs.length * pr.step_s}
        min={top - 24}
        max={top}
        unit="LUFS"
        {...(now === undefined ? {} : { now })}
      />
      <span className={s.legend}>
        <span>
          dip {fixed(pr.hole_lu, 1)} LU · limit {fixed(pr.hole_limit_lu, 1)}
        </span>
        <span>
          jump {fixed(pr.jump_db, 1)} dB · limit {fixed(pr.jump_limit_db, 1)}
        </span>
      </span>
    </div>
  );
}

export function Reveal(p: RevealProps) {
  const d = p.transition;
  const cause = causeLabel(d.cause);
  const inc = p.visuals.details.get(d.to);
  const beat = 60 / (d.decks[0]?.played_bpm ?? d.decks[0]?.native_bpm ?? 120);
  const bars = Math.max(0, Math.ceil(p.startsIn / (beat * (inc?.beats_per_bar ?? 4))));
  return (
    <div className={s.safe} style={{ gridTemplateRows: "auto minmax(0, 1fr) auto" }}>
      <div className={s.topRow}>
        <span className={s.state}>
          {p.step === "candidates"
            ? "Choosing the next song"
            : p.step === "lock"
              ? "Chosen"
              : "Lining up"}
          {cause && <span className={s.cause}>{cause}</span>}
        </span>
        <span className={s.facts}>
          <span>{technique(d.template)}</span>
          <span>in {mss(p.startsIn)}</span>
        </span>
      </div>
      {(p.step === "candidates" || p.step === "lock") && d.shortlist.length > 0 ? (
        <Candidates p={p} locked={p.step === "lock"} />
      ) : (
        <Align p={p} k={p.step === "align" ? p.progress : 1} />
      )}
      {(p.step === "plan" || p.step === "hold") && (
        <div className={s.panels}>
          <MoveCurves d={d} />
          <LevelCurves d={d} />
        </div>
      )}
      {p.step === "hold" && (
        <div className={s.hero}>
          <span className={s.state}>Mixing in</span>
          <Readout label="bars" value={String(bars)} size="big" align="end" />
        </div>
      )}
    </div>
  );
}
