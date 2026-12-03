// "How was that?": thumbs up or down on the latest transition, then optional reasons (FB-03).
//
// One tap records the verdict; each reason chip updates the rating. The card never takes
// focus or covers anything, and goes when the transition can no longer be rated. A rating
// that the engine refuses or does not receive says so and stays for a retry.
//
// The owner's request (ADR 0031): once a transition is rated the card goes, after a quiet
// "Saved" of at most `ACK_MS`, and never comes back for it. A thumbs-up is the whole rating; a
// thumbs-down waits for its reasons until Done, or until `REASONS_IDLE_MS` pass without a
// touch. The card is collapsed to a slim "Rate" handle by default (it fades with the controls);
// the handle or R opens it, Hide or R closes it, and the choice is remembered in this browser.
// G and B work collapsed: B opens the card for its reasons, for this transition only.

import { useCallback, useEffect, useId, useRef, useState } from "react";
import { ApiError } from "../../api/client.ts";
import { useClock, useStatus } from "../../api/hooks.tsx";
import type { Reason, TransitionView, Verdict } from "../../api/types.gen.ts";
import { useClient } from "../../app/deps.tsx";
import { trackLabel } from "../../design/format.ts";
import { Button } from "../../design/primitives.tsx";
import s from "./now.module.css";
import { FIRST_REASONS, loadPicked, notePicked, REASON_LABELS, reasonsFor } from "./reasons.ts";
import { TEMPLATE_LABELS } from "./templates.ts";

interface Draft {
  id: string;
  verdict: Verdict;
  reasons: Reason[];
}

/** The quiet acknowledgement after a rating, ms, before the card goes. */
export const ACK_MS = 1200;
/** A thumbs-down's reason step ends this long after the last touch, ms. */
export const REASONS_IDLE_MS = 8000;

const EXPANDED_KEY = "dj.rate.expanded";

/** Whether the owner left the card open in this browser (collapsed when never chosen). */
export function loadExpanded(): boolean {
  try {
    return localStorage.getItem(EXPANDED_KEY) === "1";
  } catch {
    return false;
  }
}

function saveExpanded(open: boolean) {
  try {
    localStorage.setItem(EXPANDED_KEY, open ? "1" : "0");
  } catch {
    // The choice holds for this page only.
  }
}

/** Where the card stands for the transition it asks about. */
type Phase = "open" | "ack" | "done";

type Save =
  | { state: "idle" }
  | { state: "saving" }
  | { state: "saved" }
  | { state: "failed"; why: string };

/** The transition the card asks about: the running one, else the last one, while rateable. */
function useTarget(): TransitionView | null {
  const { now_s } = useClock();
  const running = useStatus((st) => st.status?.transition ?? null);
  const last = useStatus((st) => st.status?.last_transition ?? null);
  const open = (t: TransitionView | null) =>
    t !== null && t.rateable_until_s !== null && (now_s === null || now_s <= t.rateable_until_s);
  if (open(running)) return running;
  if (open(last)) return last;
  return null;
}

const editing = (el: Element | null) =>
  el instanceof HTMLInputElement ||
  el instanceof HTMLTextAreaElement ||
  el instanceof HTMLSelectElement ||
  (el instanceof HTMLElement && el.isContentEditable);

/**
 * `resting`: a sheet is open over the show; the card waits under it and its keys rest.
 * `controlsShown`: the controls over the show are shown; the collapsed handle fades with them.
 */
export function RateCard({
  resting = false,
  controlsShown = true,
}: {
  resting?: boolean;
  controlsShown?: boolean;
} = {}) {
  const target = useTarget();
  const client = useClient();
  const bodyId = useId();
  const [draft, setDraft] = useState<Draft | null>(null);
  const [save, setSave] = useState<Save>({ state: "idle" });
  const [more, setMore] = useState(false);
  // The host's habits, read once per card (the order never shifts under a finger).
  const [picked, setPicked] = useState(loadPicked);
  const [expanded, setExpanded] = useState(loadExpanded);
  // B while collapsed opens the card for this transition's reasons, without changing the choice.
  const [peek, setPeek] = useState(false);
  const [phase, setPhase] = useState<Phase>("open");
  const [reasonsOver, setReasonsOver] = useState(false);

  // A new transition starts a new card.
  const targetId = target?.id ?? null;
  const lastId = useRef<string | null>(null);
  useEffect(() => {
    if (targetId !== lastId.current) {
      lastId.current = targetId;
      setDraft(null);
      setSave({ state: "idle" });
      setMore(false);
      setPicked(loadPicked());
      setPeek(false);
      setPhase("open");
      setReasonsOver(false);
    }
  }, [targetId]);

  const mine = draft !== null && draft.id === targetId;
  // Rated before this card saw it (another page, a reload): nothing left to ask.
  const ratedElsewhere = !mine && target?.rating != null;
  const open = expanded || peek;

  const toggleOpen = useCallback(() => {
    const next = !open;
    setExpanded(next);
    setPeek(false);
    saveExpanded(next);
  }, [open]);

  const shown: Draft | null =
    draft && draft.id === targetId
      ? draft
      : target?.rating
        ? {
            id: target.id,
            verdict: target.rating.verdict,
            reasons: target.rating.reasons,
          }
        : null;

  const send = useCallback(
    async (next: Draft) => {
      setDraft(next);
      setSave({ state: "saving" });
      try {
        const ack = await client.rate({
          transition: next.id,
          verdict: next.verdict,
          reasons: next.reasons,
        });
        setSave(ack.accepted ? { state: "saved" } : { state: "failed", why: ack.message });
      } catch (err) {
        setSave({
          state: "failed",
          why: err instanceof ApiError ? err.message : "The rating was not sent.",
        });
      }
    },
    [client],
  );

  const choose = useCallback(
    (verdict: Verdict) => {
      if (!target) return;
      if (verdict === "down" && !open) setPeek(true);
      if (shown?.verdict === verdict) return;
      setReasonsOver(false);
      void send({ id: target.id, verdict, reasons: [] });
    },
    [target, shown, send, open],
  );

  const toggle = useCallback(
    (reason: Reason) => {
      if (!shown) return;
      const adding = !shown.reasons.includes(reason);
      if (adding) notePicked(reason);
      const reasons = adding
        ? [...shown.reasons, reason]
        : shown.reasons.filter((r) => r !== reason);
      void send({ ...shown, reasons });
    },
    [shown, send],
  );

  const all =
    target && shown?.verdict === "down" ? reasonsFor(shown.verdict, target.template, picked) : [];
  const visible = more ? all : all.slice(0, FIRST_REASONS);

  // A thumbs-down's reason step ends after a pause without a touch.
  const waitingReasons = mine && draft.verdict === "down" && !reasonsOver;
  // biome-ignore lint/correctness/useExhaustiveDependencies: each new draft (a touch) restarts the wait
  useEffect(() => {
    if (!waitingReasons) return;
    const t = setTimeout(() => setReasonsOver(true), REASONS_IDLE_MS);
    return () => clearTimeout(t);
  }, [waitingReasons, draft]);

  // Rated and saved: a quiet "Saved", then the card goes for good.
  const rated = mine && save.state === "saved" && (draft.verdict === "up" || reasonsOver);
  useEffect(() => {
    if (rated && phase === "open") setPhase("ack");
  }, [rated, phase]);
  useEffect(() => {
    if (phase !== "ack") return;
    const t = setTimeout(() => setPhase("done"), ACK_MS);
    return () => clearTimeout(t);
  }, [phase]);
  const asking = target !== null && phase === "open" && !rated && !ratedElsewhere;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        !asking ||
        resting ||
        e.metaKey ||
        e.ctrlKey ||
        e.altKey ||
        editing(document.activeElement)
      )
        return;
      const k = e.key.toLowerCase();
      if (k === "g") choose("up");
      else if (k === "b") choose("down");
      else if (k === "r") toggleOpen();
      else if (/^[1-6]$/.test(k) && open) {
        const r = visible[Number(k) - 1];
        if (r) toggle(r);
      } else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [asking, choose, toggle, toggleOpen, visible, resting, open]);

  if (!target || phase === "done" || ratedElsewhere) return null;
  if (!asking) {
    return (
      <section className={s.rate} aria-label="Rate the transition" data-slim="true">
        <p className={s.ack} role="status">
          Saved: rated {draft?.verdict === "down" ? "bad" : "good"}.
        </p>
      </section>
    );
  }
  if (!open) {
    return (
      <section className={s.rate} aria-label="Rate the transition" data-slim="true">
        <button
          type="button"
          className={s.handle}
          data-shown={controlsShown}
          aria-expanded={false}
          aria-keyshortcuts="R"
          title="Rate the transition (R); G good, B bad"
          onClick={toggleOpen}
        >
          Rate <kbd className={s.kbd}>R</kbd>
        </button>
      </section>
    );
  }
  return (
    <section className={s.rate} aria-label="Rate the transition">
      <div className={s.rateTop}>
        <div className={s.rateHead}>
          <h3 className={s.rateTitle}>How was that?</h3>
          <span className={s.meta}>
            {TEMPLATE_LABELS[target.template]} into {trackLabel(target.to)}
          </span>
        </div>
        <button
          type="button"
          className={s.hide}
          aria-expanded={true}
          aria-controls={bodyId}
          aria-keyshortcuts="R"
          title="Collapse the rating card (R)"
          onClick={toggleOpen}
        >
          Hide <kbd className={s.kbd}>R</kbd>
        </button>
      </div>
      <div id={bodyId} className={s.rateBody}>
        <div className={s.rateButtons}>
          <Button
            aria-pressed={shown?.verdict === "up"}
            className={shown?.verdict === "up" ? s.chosen : undefined}
            onClick={() => choose("up")}
            title="Good (G)"
          >
            👍 Good <kbd className={s.kbd}>G</kbd>
          </Button>
          <Button
            aria-pressed={shown?.verdict === "down"}
            className={shown?.verdict === "down" ? s.chosen : undefined}
            onClick={() => choose("down")}
            title="Bad (B)"
          >
            👎 Bad <kbd className={s.kbd}>B</kbd>
          </Button>
        </div>
        {shown?.verdict === "down" && (
          <fieldset className={s.chips}>
            <legend className="visually-hidden">What was wrong (optional)</legend>
            {visible.map((r, i) => (
              <button
                key={r}
                type="button"
                className={s.chip}
                aria-pressed={shown.reasons.includes(r)}
                onClick={() => toggle(r)}
              >
                {REASON_LABELS[r]}
                {i < FIRST_REASONS && !more && <kbd className={s.kbd}>{i + 1}</kbd>}
              </button>
            ))}
            {!more && all.length > FIRST_REASONS && (
              <button type="button" className={s.chip} onClick={() => setMore(true)}>
                More…
              </button>
            )}
            <button type="button" className={s.chip} onClick={() => setReasonsOver(true)}>
              Done
            </button>
          </fieldset>
        )}
        <p className={s.meta} role="status">
          {save.state === "saving" && "Saving…"}
          {save.state === "saved" && "Saved: it goes into the feedback report."}
          {save.state === "failed" && (
            <span className={s.failed}>
              Not saved: {save.why}{" "}
              {shown && (
                <Button onClick={() => void send(shown)} className={s.retry}>
                  Retry
                </Button>
              )}
            </span>
          )}
        </p>
      </div>
    </section>
  );
}
