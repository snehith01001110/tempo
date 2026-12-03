// The show, its three sheets (Library, Set log, Health: SH-08) and the room display (its own
// window), switched on the URL hash. No router library: five routes do not need one.

import { useSyncExternalStore } from "react";

export const ROUTES = [
  { id: "now", label: "Now" },
  { id: "library", label: "Library" },
  { id: "log", label: "Set log" },
  { id: "health", label: "Health" },
] as const;

export type Route = (typeof ROUTES)[number]["id"] | "display";

function routeOf(hash: string): Route {
  const id = hash.replace(/^#\/?/, "");
  if (id === "display") return "display";
  return ROUTES.find((r) => r.id === id)?.id ?? "now";
}

const subscribe = (cb: () => void) => {
  window.addEventListener("hashchange", cb);
  return () => window.removeEventListener("hashchange", cb);
};

export function useRoute(): Route {
  return useSyncExternalStore(subscribe, () => routeOf(window.location.hash));
}
