// Short-lived notices, mostly command acknowledgements.

import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import { type ToastData, ToastRegion } from "../design/primitives.tsx";

type Push = (toast: Omit<ToastData, "id">, ttlMs?: number) => void;
const ToastContext = createContext<Push | null>(null);

let seq = 0;

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastData[]>([]);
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
  useEffect(() => {
    const all = timers.current;
    return () => {
      for (const t of all.values()) clearTimeout(t);
    };
  }, []);
  return (
    <ToastContext.Provider value={push}>
      {children}
      <ToastRegion toasts={toasts} onDismiss={dismiss} />
    </ToastContext.Provider>
  );
}

export function useToasts(): Push {
  const push = useContext(ToastContext);
  if (!push) throw new Error("useToasts outside <ToastProvider>");
  return push;
}
