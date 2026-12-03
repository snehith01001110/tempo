// The library, fetched once per engine session (the engine reads it once at start-up).

import { useEffect, useState } from "react";
import { useStatus } from "../api/hooks.tsx";
import type { LibraryView } from "../api/types.gen.ts";
import { allowLetterCodes } from "../design/keys.ts";
import { useClient } from "./deps.tsx";

export type LibraryState =
  | { kind: "loading" }
  | { kind: "ready"; library: LibraryView }
  | { kind: "error"; message: string };

export function useLibrary(): LibraryState {
  const client = useClient();
  const epoch = useStatus((s) => s.sessionEpoch);
  const [state, setState] = useState<LibraryState>({ kind: "loading" });
  // biome-ignore lint/correctness/useExhaustiveDependencies: refetch when the engine restarts (new epoch)
  useEffect(() => {
    let live = true;
    setState({ kind: "loading" });
    client.getLibrary().then(
      (library) => {
        if (!live) return;
        // The build says whether number-and-letter key codes may be offered (ADR 0041).
        allowLetterCodes(library.letter_key_codes);
        setState({ kind: "ready", library });
      },
      (err: unknown) =>
        live &&
        setState({ kind: "error", message: err instanceof Error ? err.message : String(err) }),
    );
    return () => {
      live = false;
    };
  }, [client, epoch]);
  return state;
}
