// Three views, switched on the URL hash. No router library: three views do not need one.

import { useSyncExternalStore } from "react";

export const ROUTES = [
  { id: "now", label: "Now" },
  { id: "library", label: "Library" },
  { id: "health", label: "Health" },
] as const;

export type Route = (typeof ROUTES)[number]["id"];

export function routeOf(hash: string): Route {
  const id = hash.replace(/^#\/?/, "");
  return ROUTES.find((r) => r.id === id)?.id ?? "now";
}

const subscribe = (cb: () => void) => {
  window.addEventListener("hashchange", cb);
  return () => window.removeEventListener("hashchange", cb);
};

export function useRoute(): Route {
  return useSyncExternalStore(subscribe, () => routeOf(window.location.hash));
}
