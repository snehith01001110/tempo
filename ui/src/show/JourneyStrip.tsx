// The set as a journey (SH-09): the strip above the song strip, drawn from `describeJourney`.
// Segments (each song's energy as its height; played dimmed, the playing one lit, the planned
// ones fainter), a tick at each transition with its family's glyph and its rating, and the
// position now. Neutral in colour: lane colours mean sound. Hovering or focusing a tick names
// the transition; a click (or Enter) opens the inspector on it. The ticks are one stop for
// the Tab key; the arrow keys move between them.

import { useRef, useState } from "react";
import type { Family, Journey } from "./journey.ts";
import s from "./show.module.css";

/** A family's glyph, 12 × 12, in the text colour. */
export function Glyph({ family }: { family: Family }) {
  const path =
    family === "blend"
      ? "M2 2 L10 10 M10 2 L2 10"
      : family === "echo"
        ? "M2 2 V10 M6 4 V10 M10 6 V10"
        : family === "filter"
          ? "M1 3 H6 Q9 3 11 11"
          : "M6 1 V11";
  return (
    <svg className={s.glyph} viewBox="0 0 12 12" width="12" height="12" aria-hidden="true">
      <path d={path} fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
    </svg>
  );
}

export function JourneyStrip({
  journey,
  onOpen,
}: {
  journey: Journey;
  /** Opens the inspector on a transition (the console); without it the ticks only name. */
  onOpen?: (id: string) => void;
}) {
  const [hover, setHover] = useState<number | null>(null);
  const [focus, setFocus] = useState(0);
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  const { segments, ticks, position } = journey;
  if (segments.length === 0) return null;
  const shown = hover === null ? null : ticks[hover];
  const roving = Math.min(focus, Math.max(0, ticks.length - 1));
  const move = (k: number) => {
    const next = Math.max(0, Math.min(ticks.length - 1, k));
    setFocus(next);
    buttons.current[next]?.focus();
  };
  return (
    // A fieldset would hold the ticks, but its box ignores the strip's height (the segments'
    // heights are shares of it): a div with the group role.
    // biome-ignore lint/a11y/useSemanticElements: see above
    <div
      className={s.journey}
      role="group"
      aria-label={`The set: ${segments.length} songs, ${ticks.filter((t) => t.when === "played").length} transitions played`}
    >
      {segments.map((g, k) => (
        <span
          // Songs may repeat in a set: the step is the key.
          // biome-ignore lint/suspicious/noArrayIndexKey: a segment is its place in the set
          key={k}
          className={s.segment}
          data-when={g.when}
          data-unknown={g.energy === null}
          style={{
            left: `${g.x0 * 100}%`,
            width: `${(g.x1 - g.x0) * 100}%`,
            height: `${Math.max(2, (g.energy ?? 0) * 100)}%`,
          }}
          aria-hidden="true"
        />
      ))}
      {position !== null && (
        <span className={s.journeyNow} style={{ left: `${position * 100}%` }} aria-hidden="true" />
      )}
      {ticks.map((t, k) => {
        const common = {
          className: s.tick,
          "data-when": t.when,
          "data-rating": t.rating ?? "none",
          style: { left: `${t.x * 100}%` },
          onPointerEnter: () => setHover(k),
          onPointerLeave: () => setHover((h) => (h === k ? null : h)),
        };
        return onOpen ? (
          <button
            key={t.id}
            type="button"
            {...common}
            ref={(el) => {
              buttons.current[k] = el;
            }}
            tabIndex={k === roving ? 0 : -1}
            aria-label={t.label}
            onFocus={() => {
              setFocus(k);
              setHover(k);
            }}
            onBlur={() => setHover((h) => (h === k ? null : h))}
            onClick={() => onOpen(t.id)}
            onKeyDown={(e) => {
              if (e.key === "ArrowRight") move(k + 1);
              else if (e.key === "ArrowLeft") move(k - 1);
              else if (e.key === "Home") move(0);
              else if (e.key === "End") move(ticks.length - 1);
              else return;
              e.preventDefault();
            }}
          >
            <Glyph family={t.family} />
          </button>
        ) : (
          <span key={t.id} {...common} role="img" aria-label={t.label}>
            <Glyph family={t.family} />
          </span>
        );
      })}
      {shown && (
        <span
          className={s.journeyLabel}
          style={{
            left: `${shown.x * 100}%`,
            // Near an end the label is held inside the strip.
            transform:
              shown.x < 0.2
                ? "translateX(-12px)"
                : shown.x > 0.8
                  ? "translateX(calc(-100% + 12px))"
                  : "translateX(-50%)",
          }}
          aria-hidden="true"
        >
          {shown.label}
        </span>
      )}
    </div>
  );
}
