// The controls over the show (SH-06, `docs/m10/4-show.md` section 2.5): a small top bar, the
// cluster at the bottom right (Skip large, Not this one and Technique small), the Next panel at
// the right edge (the M9 Next card with Take 1 to 3, and Requests with /), and the keys sheet.
// They appear on input and fade after 3 s (`controls.ts`); a faded control can still be
// reached by the keyboard, and reaching it shows them all again.

import { useEffect, useId, useRef } from "react";
import { shallowEqual, useStatus } from "../api/hooks.tsx";
import type { TemplateKind, TransitionDetailView } from "../api/types.gen.ts";
import { useCommand } from "../app/commands.ts";
import { FolderButton, StopButton } from "../app/music.tsx";
import { Badge, Button } from "../design/primitives.tsx";
import { technique } from "../display/words.ts";
import { DisplayButton } from "../host/DisplayButton.tsx";
import { KeyHint } from "../host/kit.tsx";
import s from "./show.module.css";

/** Every key of the show, for the `?` sheet and the tests. */
export const KEYS: { key: string; does: string }[] = [
  { key: "S", does: "Skip: leave this song at the next good moment; again for sooner" },
  { key: "N", does: "Not this one: plan another song next" },
  { key: "T", does: "Technique: choose how the next transition is made" },
  { key: "1 2 3", does: "Take the first, second or third song also considered" },
  { key: "/", does: "Search the library to request a song" },
  { key: "I", does: "The inspector: why the next transition is what it is (again to close it)" },
  {
    key: "G  B",
    does: "Rate the transition that just ended good or bad; after bad, 1 to 6 for reasons",
  },
  { key: "R", does: "Open or collapse the rating card (it stays as you leave it)" },
  { key: "L", does: "Library (again to close it)" },
  { key: "F", does: "Fullscreen" },
  { key: "?", does: "These keys" },
  {
    key: "Esc",
    does: "Close a menu, this sheet, the inspector, or the Library, Set log or Health",
  },
];

const CONNECTION = {
  connecting: "connecting",
  live: "live",
  stalled: "stalled",
  stale: "reconnecting",
  offline: "offline",
} as const;

/** Green when every fault counter is zero; a fault turns it red with the number beside it. */
function HealthDot({ href, ...rest }: { href: string; "aria-current"?: "page" | undefined }) {
  const m = useStatus((st) => st.status?.metrics ?? null, shallowEqual);
  const faults = m ? m.xruns + m.resyncs + m.plan_errors : 0;
  return (
    <a
      className={s.health}
      href={href}
      {...rest}
      data-faults={faults}
      aria-label={faults === 0 ? "Engine health: no faults" : `Engine health: ${faults} faults`}
    >
      <span className={s.dot} aria-hidden="true" />
      {faults > 0 && <span aria-hidden="true">{faults}</span>}
    </a>
  );
}

export async function toggleFullscreen() {
  try {
    if (document.fullscreenElement) await document.exitFullscreen();
    else await document.documentElement.requestFullscreen();
  } catch {
    // Refused (no user gesture, or not allowed here): the window stays as it is.
  }
}

/** Top right, small: Library, Set log, health, the music folder, Open display, Fullscreen,
 * Stop (small, far from Skip), and the keys. */
export function TopBar({
  onKeys,
  sheet = null,
}: {
  onKeys: () => void;
  /** The sheet open over the show (SH-08): its link is the current page; again closes it. */
  sheet?: "library" | "log" | "health" | null;
}) {
  const connection = useStatus((st) => st.connection);
  const link = (kind: "library" | "log" | "health") => ({
    href: sheet === kind ? "#/" : `#/${kind}`,
    "aria-current": sheet === kind ? ("page" as const) : undefined,
  });
  return (
    <nav className={s.topBar} aria-label="Show controls">
      <a className={s.barLink} {...link("library")}>
        Library <KeyHint k="L" />
      </a>
      <a className={s.barLink} {...link("log")}>
        Set log
      </a>
      <HealthDot {...link("health")} />
      <Badge
        tone={connection === "live" ? "ok" : connection === "connecting" ? "neutral" : "danger"}
      >
        <span className="visually-hidden">Engine connection: </span>
        {CONNECTION[connection]}
      </Badge>
      <FolderButton />
      <DisplayButton />
      <Button onClick={() => void toggleFullscreen()}>
        Fullscreen <KeyHint k="F" />
      </Button>
      <StopButton />
      <Button onClick={onKeys} aria-label="Keys" aria-haspopup="dialog">
        ?
      </Button>
    </nav>
  );
}

/** The forms this pair allows, with their scores (lower is better), as a short menu. */
export function TechniqueMenu({
  detail,
  onClose,
}: {
  detail: TransitionDetailView | null;
  onClose: () => void;
}) {
  const tech = useCommand("Technique");
  const live = useStatus((st) => st.connection === "live");
  const first = useRef<HTMLButtonElement | null>(null);
  useEffect(() => {
    first.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  const forms = detail?.techniques ?? [];
  return (
    <fieldset className={s.menu} aria-label="Techniques">
      {forms.length === 0 && <span className={s.muted}>No other technique fits this pair.</span>}
      {forms.map((t, k) => (
        <Button
          key={t.template}
          {...(k === 0 ? { ref: first } : {})}
          disabled={!live}
          aria-current={t.template === detail?.template ? "true" : undefined}
          onClick={() => {
            void tech.send({ kind: "technique", template: t.template as TemplateKind });
            onClose();
          }}
        >
          {technique(t.template)} <span className={s.mono}>{t.cost.toFixed(2)}</span>
        </Button>
      ))}
    </fieldset>
  );
}

/** The `?` sheet: every key. A dialog; Escape or the button closes it. */
export function KeysSheet({ onClose }: { onClose: () => void }) {
  const title = useId();
  const close = useRef<HTMLButtonElement | null>(null);
  useEffect(() => {
    const back = document.activeElement as HTMLElement | null;
    close.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      back?.focus?.();
    };
  }, [onClose]);
  return (
    <div className={s.sheet} role="dialog" aria-modal="true" aria-labelledby={title}>
      <h2 id={title} className={s.sheetTitle}>
        Keys
      </h2>
      <dl className={s.keys}>
        {KEYS.map((k) => (
          <div key={k.key} className={s.keyRow}>
            <dt>
              <kbd>{k.key}</kbd>
            </dt>
            <dd>{k.does}</dd>
          </div>
        ))}
      </dl>
      <p className={s.muted}>Keys do nothing while you type in a field.</p>
      <Button ref={close} onClick={onClose}>
        Close <KeyHint k="Esc" />
      </Button>
    </div>
  );
}
