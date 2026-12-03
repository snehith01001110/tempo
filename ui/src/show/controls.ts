// When the controls over the show are shown (SH-06, `docs/m10/4-show.md` section 2.5): they
// appear when the pointer moves or a key is pressed and fade 3 s after the last input; they
// stay while anything is focused, while the set is stopped, and while a banner reports a fault.

import { useCallback, useEffect, useRef, useState } from "react";

/** The controls fade this long after the last input, ms. */
export const CONTROLS_FADE_MS = 3000;

/** What keeps the controls up whatever the time. */
export interface Holds {
  /** A control or a field has the keyboard focus. */
  focused: boolean;
  /** No set is playing. */
  stopped: boolean;
  /** A banner reports a fault now (the connection lost or stalled, the folder failed). */
  banner: boolean;
  /** A sheet or a menu of the controls is open. */
  open: boolean;
}

/** Whether the controls are shown at `now`, the last input at `last` (ms). Pure. */
export function controlsShown(last: number, now: number, holds: Holds): boolean {
  if (holds.focused || holds.stopped || holds.banner || holds.open) return true;
  return now - last < CONTROLS_FADE_MS;
}

/** Whether the element with the focus holds the controls: a control, a field, a panel. */
export function holdsFocus(el: Element | null): boolean {
  if (!el || el === document.body || el === document.documentElement) return false;
  // The main region takes the focus from the skip link; that is not a control.
  if (el.tagName === "MAIN") return false;
  return true;
}

/**
 * The controls' state: shown from the first render, then by input and the holds. Input is
 * any pointer movement, press, wheel or key in the window; focus changes re-check the holds.
 */
export function useControls(holds: Omit<Holds, "focused">): {
  shown: boolean;
  /** Show them now (a key the page handled itself, a toast). */
  poke: () => void;
} {
  const last = useRef(performance.now());
  const [focused, setFocused] = useState(false);
  const [timedOut, setTimedOut] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const arm = useCallback(() => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => setTimedOut(true), CONTROLS_FADE_MS);
  }, []);
  const poke = useCallback(() => {
    last.current = performance.now();
    setTimedOut(false);
    arm();
  }, [arm]);

  useEffect(() => {
    arm();
    const onInput = () => poke();
    const onFocus = () => setFocused(holdsFocus(document.activeElement));
    // After a blur the focus has not moved on yet: look once it has.
    const onBlur = () => setTimeout(onFocus, 0);
    const events = ["pointermove", "pointerdown", "wheel", "keydown"] as const;
    for (const e of events) window.addEventListener(e, onInput, { passive: true });
    window.addEventListener("focusin", onFocus);
    window.addEventListener("focusout", onBlur);
    onFocus();
    return () => {
      for (const e of events) window.removeEventListener(e, onInput);
      window.removeEventListener("focusin", onFocus);
      window.removeEventListener("focusout", onBlur);
      if (timer.current) clearTimeout(timer.current);
    };
  }, [arm, poke]);

  const now = timedOut ? last.current + CONTROLS_FADE_MS : last.current;
  return { shown: controlsShown(last.current, now, { ...holds, focused }), poke };
}
