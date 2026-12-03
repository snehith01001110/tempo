// Solo (HU-13): a song plays alone. Calm: one hero waveform at the playhead, the whole song
// below with its sections and the point where the DJ will leave, the time to the next mix as
// the big number. The next song is not named here: the reveal does that.

import type { TrackDetailView, TrackView } from "../api/types.gen.ts";
import { Artwork } from "../design/Artwork.tsx";
import { trackLabel } from "../design/format.ts";
import { DEFAULT_KEY_NOTATION, keyText } from "../design/keys.ts";
import { fixed, mss, Readout } from "../host/kit.tsx";
import { DeckCanvas } from "../waveform/DeckCanvas.tsx";
import { Overview } from "../waveform/Overview.tsx";
import { LANE_LABEL, LANE_TOKEN } from "../waveform/palette.ts";
import s from "./display.module.css";
import { soloDeck, type Visuals } from "./model.ts";

export interface SoloProps {
  visuals: Visuals;
  track: TrackView;
  /** The song's position at output time `at`, and how fast it plays. */
  position: number;
  rate: number;
  at: number;
  /** Output time to draw (frozen), or a clock read every frame. */
  time?: number;
  clock?: () => number;
  /** Seconds to the next mix; null without one. */
  nextMixIn: number | null;
  /** Where the DJ will leave this song, seconds of it. */
  exitS: number | null;
  /** The output's momentary loudness, LUFS. */
  outputLufs?: number | null;
}

/** Lane labels beside a deck. */
export function LaneLabels({
  detail,
  lanes,
}: {
  detail: TrackDetailView | null;
  lanes?: string[];
}) {
  const kinds = (lanes ?? detail?.waveform?.lanes ?? ["low", "mid", "high"]) as Array<
    keyof typeof LANE_LABEL
  >;
  return (
    <div className={s.laneLabels} style={{ gridTemplateRows: `repeat(${kinds.length}, 1fr)` }}>
      {kinds.map((k) => (
        <span key={k} style={{ color: `var(${LANE_TOKEN[k]})` }}>
          {LANE_LABEL[k]}
        </span>
      ))}
    </div>
  );
}

export function Solo(p: SoloProps) {
  const detail = p.visuals.details.get(p.track.id) ?? null;
  const deck = soloDeck(p.visuals, p.track.id, p.at, p.position, p.rate);
  const t = p.time ?? p.at;
  const pos = p.position + (t - p.at) * p.rate;
  const bpm = detail?.track.bpm ?? null;
  return (
    <div className={s.safe}>
      <div className={s.topRow}>
        <span className={s.state}>Listening</span>
        <span className={s.facts}>
          <span>{fixed(bpm === null ? null : bpm * p.rate, 1)} BPM</span>
          <span>{keyText(detail?.track, DEFAULT_KEY_NOTATION)}</span>
          {p.outputLufs != null && <span>{fixed(p.outputLufs, 1)} LUFS</span>}
        </span>
      </div>
      <div className={s.hero}>
        <div className={s.song}>
          <Artwork
            id={p.track.id}
            musicKey={detail?.track}
            art={detail?.art ?? false}
            size="14vh"
          />
          <div style={{ minWidth: 0 }}>
            <div className={s.title}>{trackLabel(p.track)}</div>
            {p.track.artist && <div className={s.artist}>{p.track.artist}</div>}
          </div>
        </div>
        <Readout
          label="Next mix in"
          value={p.nextMixIn === null ? "—" : mss(p.nextMixIn)}
          size="big"
          align="end"
        />
      </div>
      <div className={s.deckArea}>
        <LaneLabels detail={detail} />
        <div className={s.waves}>
          <DeckCanvas
            decks={[deck]}
            seconds={16}
            label={`Waveform of ${trackLabel(p.track)}`}
            {...(p.clock ? { clock: p.clock } : { time: t })}
          />
        </div>
      </div>
      <div className={s.bottom}>
        {detail ? (
          <Overview detail={detail} position={pos} exitS={p.exitS} height="7vh" />
        ) : (
          <span />
        )}
        <span className={s.time}>
          {mss(pos)} / {mss(detail?.track.duration_s)}
        </span>
      </div>
    </div>
  );
}
