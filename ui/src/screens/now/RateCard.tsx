// "How was that?": thumbs up or down on the latest transition, then optional reasons (FB-03).
//
// One tap records the verdict; each reason chip updates the rating. The card never takes
// focus or covers anything, and goes when the transition can no longer be rated. A rating
// that the engine refuses or does not receive says so and stays for a retry.

import { useCallback, useEffect, useRef, useState } from "react";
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

/** `resting`: a sheet is open over the show; the card waits under it and its keys rest. */
export function RateCard({ resting = false }: { resting?: boolean } = {}) {
  const target = useTarget();
  const client = useClient();
  const [draft, setDraft] = useState<Draft | null>(null);
  const [save, setSave] = useState<Save>({ state: "idle" });
  const [more, setMore] = useState(false);
  // The host's habits, read once per card (the order never shifts under a finger).
  const [picked, setPicked] = useState(loadPicked);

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
    }
  }, [targetId]);

  const shown: Draft | null =
    draft && draft.id === targetId
      ? draft
      : target?.rating
        ? { id: target.id, verdict: target.rating.verdict, reasons: target.rating.reasons }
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
      if (shown?.verdict === verdict) return;
      void send({ id: target.id, verdict, reasons: [] });
    },
    [target, shown, send],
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

  const all = target && shown ? reasonsFor(shown.verdict, target.template, picked) : [];
  const visible = more ? all : all.slice(0, FIRST_REASONS);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        !target ||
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
      else if (/^[1-6]$/.test(k)) {
        const r = visible[Number(k) - 1];
        if (r) toggle(r);
      } else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [target, choose, toggle, visible, resting]);

  if (!target) return null;
  return (
    <section className={s.rate} aria-label="Rate the transition">
      <div className={s.rateHead}>
        <h3 className={s.rateTitle}>How was that?</h3>
        <span className={s.meta}>
          {TEMPLATE_LABELS[target.template]} into {trackLabel(target.to)}
        </span>
      </div>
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
      {shown && (
        <fieldset className={s.chips}>
          <legend className="visually-hidden">
            {shown.verdict === "up" ? "What was good" : "What was wrong"} (optional)
          </legend>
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
        </fieldset>
      )}
      <p className={s.meta} role="status">
        {save.state === "saving" && "Saving…"}
        {save.state === "saved" && "Saved: it goes into the feedback report."}
        {save.state === "idle" && shown && "Saved earlier; you can still change it."}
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
    </section>
  );
}
