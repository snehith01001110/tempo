// Short-lived notices, mostly command acknowledgements.

import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { type ToastData, ToastRegion } from "../design/primitives.tsx";

type Push = (toast: Omit<ToastData, "id">, ttlMs?: number) => void;
const ToastContext = createContext<Push | null>(null);

/** The toasts, for a place that shows them instead of the fixed corner (`ToastsAbove`). */
interface Host {
  toasts: ToastData[];
  dismiss: (id: string) => void;
  /** Shown elsewhere until the returned function is called. */
  claim: () => () => void;
}
const HostContext = createContext<Host | null>(null);

let seq = 0;

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastData[]>([]);
  const [claims, setClaims] = useState(0);
  const timers = useRef(new Map<string, ReturnType<typeof setTimeout>>());
  const dismiss = useCallback((id: string) => {
    setToasts((all) => all.filter((t) => t.id !== id));
    const timer = timers.current.get(id);
    if (timer) clearTimeout(timer);
    timers.current.delete(id);
  }, []);
  const push = useCallback<Push>(
    (toast, ttlMs = 6000) => {
      seq += 1;
      const id = `toast-${seq}`;
      // Keep the newest few; older ones make room.
      setToasts((all) => [...all.slice(-3), { ...toast, id }]);
      timers.current.set(
        id,
        setTimeout(() => dismiss(id), ttlMs),
      );
    },
    [dismiss],
  );
  const claim = useCallback(() => {
    setClaims((n) => n + 1);
    return () => setClaims((n) => n - 1);
  }, []);
  const host = useMemo(() => ({ toasts, dismiss, claim }), [toasts, dismiss, claim]);
  useEffect(() => {
    const all = timers.current;
    return () => {
      for (const t of all.values()) clearTimeout(t);
    };
  }, []);
  return (
    <ToastContext.Provider value={push}>
      <HostContext.Provider value={host}>
        {children}
        {claims === 0 && <ToastRegion toasts={toasts} onDismiss={dismiss} />}
      </HostContext.Provider>
    </ToastContext.Provider>
  );
}

export function useToasts(): Push {
  const push = useContext(ToastContext);
  if (!push) throw new Error("useToasts outside <ToastProvider>");
  return push;
}

/**
 * The toasts stacked just above the (positioned) box this is placed in, instead of the fixed
 * bottom-left corner, while `active`: over the show, above the rate card, which they would
 * otherwise cover.
 */
export function ToastsAbove({ active }: { active: boolean }) {
  const host = useContext(HostContext);
  if (!host) throw new Error("ToastsAbove outside <ToastProvider>");
  const { claim } = host;
  // Before paint: the corner's region never shows the same toasts for a frame.
  useLayoutEffect(() => (active ? claim() : undefined), [active, claim]);
  if (!active) return null;
  return <ToastRegion toasts={host.toasts} onDismiss={host.dismiss} above />;
}
