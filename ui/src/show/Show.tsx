// The console's main route (SH-04, ADR 0031): the show, with the controls of the M9 control
// screen over it. While a set plays: the landscape, the words over it, Skip, the transition
// running, the rate card, and the Next panel (the shortlist with Take, requests) one press away.
// Before and after: the still states over the plain, or over the last picture, dimmed.
// Keys: S skip, N not this one, / search the library. Nothing fires while typing.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useClock, useStatus } from "../api/hooks.tsx";
import { useCommand } from "../app/commands.ts";
import { useLibraryStatus, useMusicAction, usePickFolder } from "../app/music.tsx";
import { editing, NextCard, Requests } from "../control/ControlScreen.tsx";
import { countdown, trackLabel } from "../design/format.ts";
import { Button } from "../design/primitives.tsx";
import { technique } from "../display/words.ts";
import { KeyHint } from "../host/kit.tsx";
import { RateCard } from "../screens/now/RateCard.tsx";
import { plainInput } from "./live.ts";
import { Stage } from "./Stage.tsx";
import { Still, type StillKind } from "./Still.tsx";
import type { SceneInput } from "./scene.ts";
import s from "./show.module.css";
import { useLiveShow, useReducedMotion } from "./useLiveShow.ts";

/** The transition running, in words: what it is and when the outgoing song is out. */
function Running() {
  const t = useStatus(
    (st) => st.status?.transition ?? null,
    (a, b) => a?.id === b?.id && a?.recipe === b?.recipe && a?.outgoing_end_s === b?.outgoing_end_s,
  );
  const { now_s } = useClock();
  if (!t) return null;
  return (
    <section className={s.caption} aria-label="Transition">
      <span>{technique(t.template)}</span>
      <span aria-hidden="true"> · </span>
      <span>
        {trackLabel(t.from)} <span aria-hidden="true">→</span>
        <span className="visually-hidden"> into </span> {trackLabel(t.to)}
      </span>
      <span aria-hidden="true"> · </span>
      <span>
        {t.from.name} is out {countdown(t.outgoing_end_s, now_s ?? t.outgoing_end_s)}
      </span>
    </section>
  );
}

/** The buttons of a still state. */
function StillActions({ kind }: { kind: StillKind }) {
  const { run, pending } = useMusicAction();
  const { pick, pending: picking } = usePickFolder();
  const connection = useStatus((st) => st.connection);
  const live = connection === "live";
  if (kind === "stopped") {
    return (
      <>
        <Button
          variant="primary"
          size="large"
          pending={pending === "resume"}
          disabled={!live || pending !== null}
          onClick={() => void run("resume")}
        >
          Resume
        </Button>
        <Button
          size="large"
          pending={pending === "play"}
          disabled={!live || pending !== null}
          onClick={() => void run("play")}
        >
          Start over
        </Button>
      </>
    );
  }
  if (kind === "empty" || kind === "failed") {
    return (
      <Button
        variant="primary"
        size="large"
        pending={picking}
        disabled={connection === "offline" || connection === "stale"}
        onClick={() => void pick()}
      >
        {picking
          ? "Choose in the picker…"
          : kind === "empty"
            ? "Choose a music folder"
            : "Choose another folder"}
      </Button>
    );
  }
  return null;
}

export function Show() {
  const show = useLiveShow();
  const reduce = useReducedMotion();
  const lib = useLibraryStatus();
  const hasSet = useStatus((st) => st.status?.playing != null);
  const live = useStatus((st) => st.connection === "live");
  const skip = useCommand("Skip");
  const veto = useCommand("Not this one");
  const [panel, setPanel] = useState(false);
  const focusSearch = useRef(false);

  // The last picture drawn, for Stopped (section 2.8).
  const lastPicture = useRef<{ t: number; input: SceneInput } | null>(null);
  const liveInput = show.input;
  const input = useCallback(
    (t: number) => {
      const i = liveInput(t);
      if (i.playing || i.transitions.length > 0) lastPicture.current = { t, input: i };
      return i;
    },
    [liveInput],
  );

  // Keys: S skip, N not this one, / the search box (on the Next panel).
  const send = useRef({ skip, veto });
  send.current = { skip, veto };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || editing(document.activeElement)) return;
      if (e.key === "s" || e.key === "S") void send.current.skip.send({ kind: "skip" });
      else if (e.key === "n" || e.key === "N") void send.current.veto.send({ kind: "veto" });
      else if (e.key === "/") {
        focusSearch.current = true;
        setPanel(true);
        document.getElementById("request-search")?.focus();
      } else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  useEffect(() => {
    if (panel && focusSearch.current) {
      focusSearch.current = false;
      document.getElementById("request-search")?.focus();
    }
  }, [panel]);

  const stillKind: StillKind | null = hasSet
    ? null
    : lib.state === "stopped" || lib.state === "analysing" || lib.state === "failed"
      ? lib.state
      : lib.state === "ready"
        ? "ready"
        : "empty";
  const plain = useMemo(() => plainInput(reduce), [reduce]);
  const plainFn = useCallback(() => plain, [plain]);
  const zero = useCallback(() => 0, []);

  if (stillKind) {
    const pic = stillKind === "stopped" ? lastPicture.current : null;
    const still = (
      <Still
        kind={stillKind}
        folder={lib.folder}
        pending={lib.pending}
        message={lib.message}
        actions={<StillActions kind={stillKind} />}
      />
    );
    return (
      <div className={s.screen}>
        {pic ? (
          <Stage
            input={() => pic.input}
            clock={() => pic.t}
            hold
            next={null}
            dimmed
            words={false}
            hudChildren={still}
          />
        ) : (
          <Stage input={plainFn} clock={zero} hold next={null} hudChildren={still} />
        )}
      </div>
    );
  }

  return (
    <div className={s.screen}>
      <Stage
        input={input}
        clock={show.clock}
        next={show.next}
        fallback={show.fallback}
        xruns={show.xruns}
      >
        <Running />
        <div className={s.rate}>
          <RateCard />
        </div>
        <div className={s.controls}>
          <Button
            aria-expanded={panel}
            aria-controls="show-next-panel"
            onClick={() => setPanel((x) => !x)}
          >
            Next and requests <KeyHint k="/" />
          </Button>
          <Button
            variant="primary"
            size="large"
            pending={skip.pending}
            disabled={!live}
            onClick={() => void skip.send({ kind: "skip" })}
            title="Ask the DJ to leave this track at the next good moment, within a minute; press again for sooner. During a transition, finish it sooner"
          >
            Skip
          </Button>
        </div>
        {panel && (
          <aside id="show-next-panel" className={s.panel} aria-label="Next and requests">
            <NextCard />
            <Requests />
          </aside>
        )}
      </Stage>
    </div>
  );
}
