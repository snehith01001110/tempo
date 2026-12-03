// Choosing the music: the folder button in the header, the analysis banner, and the call to
// action when nothing is loaded yet (ADR 0021).

import { useCallback, useState } from "react";
import { ApiError } from "../api/client.ts";
import { shallowEqual, useStatus } from "../api/hooks.tsx";
import type { LibraryStatus } from "../api/types.gen.ts";
import { Banner, Button } from "../design/primitives.tsx";
import { useClient } from "./deps.tsx";
import s from "./shell.module.css";
import { useToasts } from "./toasts.tsx";

/** The last part of a folder path, for display. */
export function folderName(path: string | null | undefined): string {
  if (!path) return "";
  const parts = path.replace(/\/+$/, "").split("/");
  return parts.at(-1) || path;
}

const EMPTY: LibraryStatus = {
  folder: null,
  state: "empty",
  pending: null,
  starts_after: null,
  starts_in_s: null,
  pool: null,
  message: null,
  without_beat_model: 0,
  work: [],
  stems: null,
};

export function useLibraryStatus(): LibraryStatus {
  return useStatus((st) => st.status?.library ?? EMPTY, shallowEqual);
}

/** Opens the folder picker on the engine's Mac and reports what happened. */
export function usePickFolder() {
  const client = useClient();
  const toast = useToasts();
  const [pending, setPending] = useState(false);
  const pick = useCallback(async () => {
    setPending(true);
    try {
      const ack = await client.pickFolder();
      if (ack.cancelled) return;
      if (ack.accepted) {
        toast({ title: `Loading ${folderName(ack.folder)}`, detail: ack.message, tone: "ok" });
      } else {
        toast({ title: "Folder not used", detail: ack.message, tone: "warn" }, 10_000);
      }
    } catch (err) {
      const message = err instanceof ApiError ? err.message : "The folder picker did not open.";
      toast({ title: "Choose folder", detail: message, tone: "danger" }, 10_000);
    } finally {
      setPending(false);
    }
  }, [client, toast]);
  return { pick, pending };
}

/** Stop, resume or start over: a pending flag and a toast with the result. */
export function useMusicAction() {
  const client = useClient();
  const toast = useToasts();
  const [pending, setPending] = useState<"stop" | "resume" | "play" | null>(null);
  const run = useCallback(
    async (action: "stop" | "resume" | "play") => {
      setPending(action);
      try {
        const ack =
          action === "stop" ? await client.stop() : await client.play(action === "resume");
        if (!ack.accepted) toast({ title: "Not done", detail: ack.message, tone: "warn" }, 8000);
      } catch (err) {
        const message = err instanceof ApiError ? err.message : "The engine did not answer.";
        toast({ title: "Not done", detail: message, tone: "danger" }, 10_000);
      } finally {
        setPending(null);
      }
    },
    [client, toast],
  );
  return { run, pending };
}

/** In the header while a set plays: stops the music (the engine keeps running). */
export function StopButton() {
  const playing = useStatus((st) => st.status?.playing != null);
  const live = useStatus((st) => st.connection === "live");
  const { run, pending } = useMusicAction();
  if (!playing) return null;
  return (
    <Button
      onClick={() => void run("stop")}
      pending={pending === "stop"}
      disabled={!live}
      title="Stop the music. Closing this page does not stop it; this does."
    >
      Stop
    </Button>
  );
}

/** About how long, in words: "about 40 s", "about 3 min", "—" when unknown. */
export function aboutHowLong(seconds: number | null): string {
  if (seconds === null) return "—";
  if (seconds < 90) return `about ${Math.max(1, Math.round(seconds))} s`;
  return `about ${Math.round(seconds / 60)} min`;
}

/** When the set starts, while its first songs are analysed (PF-03). */
export function startLine(startsAfter: number | null, startsInS: number | null): string {
  if (startsAfter === null) return "Finding the songs in the folder.";
  if (startsAfter === 0) return "The set is starting.";
  const songs = startsAfter === 1 ? "1 more song is" : `${startsAfter} more songs are`;
  return startsInS === null
    ? `The set starts after ${songs} analysed.`
    : `The set starts after ${songs} analysed, in ${aboutHowLong(startsInS)}.`;
}

/** In the header: which folder is playing, and the button to choose another. */
export function FolderButton() {
  const lib = useLibraryStatus();
  const connection = useStatus((st) => st.connection);
  const { pick, pending } = usePickFolder();
  const name = folderName(lib.folder);
  return (
    <div className={s.folder}>
      {name && (
        <span className={s.folderName} title={lib.folder ?? ""}>
          {name}
        </span>
      )}
      <Button
        onClick={() => void pick()}
        pending={pending}
        disabled={connection === "offline" || connection === "stale" || lib.state === "analysing"}
        title="Opens a folder picker on the Mac running the engine"
      >
        {pending ? "Choose in the picker…" : name ? "Change music" : "Choose music"}
      </Button>
    </div>
  );
}

/** While a folder is analysed, or when it could not be used. */
export function LibraryBanner() {
  const lib = useLibraryStatus();
  const playing = useStatus((st) => st.status?.playing != null);
  if (lib.state === "analysing") {
    const keep = playing ? " The current set keeps playing until the new one starts." : "";
    return (
      <Banner>
        Analysing {folderName(lib.folder)}… {startLine(lib.starts_after, lib.starts_in_s)}
        {keep}
      </Banner>
    );
  }
  if (lib.state === "ready" && lib.without_beat_model > 0) {
    return (
      <Banner tone="warn">
        {lib.without_beat_model} {lib.without_beat_model === 1 ? "track was" : "tracks were"}{" "}
        analysed without the beat model, so few transitions can be beat-matched. Run
        scripts/fetch-models; the next start analyses them again.
      </Banner>
    );
  }
  if (lib.state === "failed") {
    return (
      <Banner tone="danger">
        Could not play {folderName(lib.folder)}: {lib.message ?? "unknown error"}
      </Banner>
    );
  }
  return null;
}
