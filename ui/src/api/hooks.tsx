// React access to the status store: a provider, a selector hook and the interpolated clock.

import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { Clock, type StatusState, type StatusStore } from "./status.ts";

const StoreContext = createContext<StatusStore | null>(null);

/** Makes `store` available below and runs it while mounted. */
export function StatusProvider({ store, children }: { store: StatusStore; children: ReactNode }) {
  useEffect(() => {
    store.start();
    return () => store.stop();
  }, [store]);
  return <StoreContext.Provider value={store}>{children}</StoreContext.Provider>;
}

export function useStore(): StatusStore {
  const store = useContext(StoreContext);
  if (!store) throw new Error("useStore outside <StatusProvider>");
  return store;
}

/**
 * A slice of the status state. The component re-renders only when the slice changes
 * (by `isEqual`, `Object.is` by default), not on every message.
 */
export function useStatus<T>(
  select: (state: StatusState) => T,
  isEqual: (a: T, b: T) => boolean = Object.is,
): T {
  const store = useStore();
  const last = useRef<{ state: StatusState; value: T } | null>(null);
  const getSelection = () => {
    const state = store.getSnapshot();
    const prev = last.current;
    if (prev && prev.state === state) return prev.value;
    const value = select(state);
    if (prev && isEqual(prev.value, value)) {
      last.current = { state, value: prev.value };
      return prev.value;
    }
    last.current = { state, value };
    return value;
  };
  return useSyncExternalStore(store.subscribe, getSelection, getSelection);
}

/** Shallow equality for small objects and arrays of primitives. */
export function shallowEqual<T>(a: T, b: T): boolean {
  if (Object.is(a, b)) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  const ka = Object.keys(a);
  const kb = Object.keys(b);
  if (ka.length !== kb.length) return false;
  return ka.every((k) =>
    Object.is((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]),
  );
}

const TICK_MS = 100;

function readClock(clock: Clock, store: StatusStore) {
  return clock.read(store.getSnapshot(), performance.now());
}

/**
 * The set clock and track position, advanced between messages. Ticks ten times a second only
 * while the page is visible: the browser shares the Mac with the audio engine.
 */
export function useClock(): { now_s: number | null; position_s: number | null } {
  const store = useStore();
  const clock = useRef<Clock | null>(null);
  clock.current ??= new Clock();
  const [value, setValue] = useState(() => readClock(clock.current ?? new Clock(), store));
  useEffect(() => {
    const c = clock.current ?? new Clock();
    let timer: ReturnType<typeof setInterval> | null = null;
    const update = () =>
      setValue((prev) => {
        const next = readClock(c, store);
        return prev.now_s === next.now_s && prev.position_s === next.position_s ? prev : next;
      });
    const run = () => {
      if (timer === null && document.visibilityState !== "hidden") {
        timer = setInterval(update, TICK_MS);
      }
    };
    const pause = () => {
      if (timer !== null) clearInterval(timer);
      timer = null;
    };
    const onVisibility = () => (document.visibilityState === "hidden" ? pause() : run());
    const unsubscribe = store.subscribe(update);
    document.addEventListener("visibilitychange", onVisibility);
    run();
    return () => {
      pause();
      unsubscribe();
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [store]);
  return value;
}
