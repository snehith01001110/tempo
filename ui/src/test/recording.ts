// Recorded status streams (scripts/record-ui-fixtures) for tests and mock mode.
import type {
  Ack,
  ApiCommand,
  FeedbackCommand,
  LibraryView,
  StatusView,
} from "../api/types.gen.ts";
import libraryJson from "./fixtures/library.json";
import setText from "./fixtures/set.jsonl?raw";

export type Entry =
  | { t_ms: number; status: StatusView }
  | { t_ms: number; command: ApiCommand; ack: Ack }
  | { t_ms: number; feedback: FeedbackCommand; ack: Ack };

export function parse(text: string): Entry[] {
  return text
    .split("\n")
    .filter((l) => l.trim() !== "")
    .map((l) => JSON.parse(l) as Entry);
}

/**
 * The recorded set: playing, requests, a refused request, a skip and its transition rated
 * down, another skip and its transition rated up.
 */
export const recordedSet: Entry[] = parse(setText);
export const recordedLibrary = libraryJson as LibraryView;

export const statuses = (entries: Entry[] = recordedSet): StatusView[] =>
  entries.flatMap((e) => ("status" in e ? [e.status] : []));

export const commands = (entries: Entry[] = recordedSet) =>
  entries.flatMap((e) => ("command" in e ? [{ command: e.command, ack: e.ack }] : []));

export const ratings = (entries: Entry[] = recordedSet) =>
  entries.flatMap((e) => ("feedback" in e ? [{ feedback: e.feedback, ack: e.ack }] : []));

/** The first recorded status that satisfies `pred`. */
export function find(pred: (s: StatusView) => boolean, entries: Entry[] = recordedSet): StatusView {
  const s = statuses(entries).find(pred);
  if (!s) throw new Error("no recorded status matches");
  return s;
}
