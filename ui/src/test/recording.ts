// Recorded status streams (scripts/record-ui-fixtures) for tests and mock mode.
import type {
  Ack,
  ApiCommand,
  FeedbackCommand,
  LibraryView,
  StatusView,
  TrackDetailView,
  TransitionDetailView,
} from "../api/types.gen.ts";
import libraryJson from "./fixtures/library.json";
import setText from "./fixtures/set.jsonl?raw";
import songsJson from "./fixtures/songs.json";
import visualsJson from "./fixtures/visuals.json";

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

/** Recorded track details, waveforms (base64) and transition details (visuals.json). */
export interface RecordedVisuals {
  tracks: Record<string, { detail: TrackDetailView; waveform: string | null }>;
  transitions: {
    planned: Record<string, TransitionDetailView>;
    running: Record<string, TransitionDetailView>;
    /** The next transition once an audition settled it (TX-04, SH-10). */
    auditioned: Record<string, TransitionDetailView>;
  };
}

export const recordedVisuals = visualsJson as unknown as RecordedVisuals;

/** Songs recorded with their stems ready when the set started (`songs.json`, SH-10): the
 * detail with events, labels and vocal lines, the mix waveform and the stem waveform. */
export interface RecordedSongs {
  tracks: Record<string, { detail: TrackDetailView; waveform: string; stems: string }>;
}

export const recordedSongs = songsJson as unknown as RecordedSongs;

/** A base64 string's bytes. */
export function fromBase64(b64: string): ArrayBuffer {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out.buffer;
}
