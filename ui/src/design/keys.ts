// How keys are shown (RL-04, ADR 0041). The engine sends each key twice: its name (`Am`) and
// its place on the circle of fifths as an Open Key code (`1m`). The operator chooses how the
// console shows them; the number-and-letter codes (`8A`) are offered only when the engine's
// build allows them (`letter_key_codes` in the library), never in the sellable build.

import { useSyncExternalStore } from "react";

/** How keys are shown. */
export type KeyNotation = "names_and_open_key" | "names" | "open_key" | "letter";

/** The notation a console starts with. */
export const DEFAULT_KEY_NOTATION: KeyNotation = "names_and_open_key";

/** Each notation, as the setting lists it. */
export const KEY_NOTATIONS: { value: KeyNotation; label: string }[] = [
  { value: "names_and_open_key", label: "Names and Open Key (A minor · 1m)" },
  { value: "names", label: "Names (A minor)" },
  { value: "open_key", label: "Open Key (1m)" },
  { value: "letter", label: "Number and letter (8A)" },
];

/** A key's place on the circle of fifths: fifths above C major or A minor, and its mode. */
export interface CirclePosition {
  fifths: number;
  minor: boolean;
}

/** Reads an Open Key code (`1m`, `12d`) or a number-and-letter code (`8A`, `12B`). */
export function parseKeyCode(code: string | null | undefined): CirclePosition | null {
  const m = code?.trim().match(/^(\d{1,2})([mdabMDAB])$/);
  if (!m) return null;
  const n = Number(m[1]);
  if (n < 1 || n > 12) return null;
  const c = (m[2] ?? "").toLowerCase();
  if (c === "m" || c === "d") return { fifths: n - 1, minor: c === "m" };
  return { fifths: (n + 4) % 12, minor: c === "a" };
}

/** The Open Key code of a position. */
export function openKey(p: CirclePosition): string {
  return `${p.fifths + 1}${p.minor ? "m" : "d"}`;
}

/** The number-and-letter code of a position. */
export function letterCode(p: CirclePosition): string {
  return `${((p.fifths + 7) % 12) + 1}${p.minor ? "A" : "B"}`;
}

/** How two positions relate for mixing, in words; null when they clash or one is unknown. */
export function keyRelation(a: CirclePosition | null, b: CirclePosition | null): string | null {
  if (!a || !b) return null;
  const d = (((a.fifths - b.fifths) % 12) + 12) % 12;
  if (d === 0 && a.minor === b.minor) return "same key";
  if (d === 0) return "relative key";
  if ((d === 1 || d === 11) && a.minor === b.minor) return "neighbouring key";
  return null;
}

/** A key name as the engine writes it (`Am`, `F#`, `Ebm`) in words: `A minor`, `F♯ major`. */
export function keyName(key: string | null | undefined): string | null {
  const m = key?.trim().match(/^([A-G])([#b]?)(m?)$/);
  if (!m) return key ?? null;
  const accidental = m[2] === "#" ? "♯" : m[2] === "b" ? "♭" : "";
  return `${m[1]}${accidental} ${m[3] ? "minor" : "major"}`;
}

/** A key in `notation`: `short` for tables and tiles, `long` where there is room. */
export function keyText(
  track: { key: string | null; key_code: string | null } | null | undefined,
  notation: KeyNotation,
  form: "short" | "long" = "short",
): string {
  if (!track) return "—";
  const p = parseKeyCode(track.key_code);
  const name = form === "long" ? keyName(track.key) : track.key;
  const code = p ? (notation === "letter" ? letterCode(p) : openKey(p)) : null;
  switch (notation) {
    case "names":
      return name ?? "—";
    case "open_key":
    case "letter":
      return code ?? "—";
    default:
      return name && code ? `${name} · ${code}` : (name ?? code ?? "—");
  }
}

/** A sort order for key codes: round the circle of fifths, minor before major. */
export function keyOrder(code: string | null | undefined): number | null {
  const p = parseKeyCode(code);
  return p ? p.fifths * 2 + (p.minor ? 0 : 1) : null;
}

// The chosen notation, kept in this browser, and whether the build allows letter codes.
const STORAGE_KEY = "dj.keys.notation";
let letterAllowed = false;
let chosen: KeyNotation = load();
const listeners = new Set<() => void>();

function load(): KeyNotation {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    return KEY_NOTATIONS.some((n) => n.value === v) ? (v as KeyNotation) : DEFAULT_KEY_NOTATION;
  } catch {
    return DEFAULT_KEY_NOTATION;
  }
}

function notify() {
  for (const l of listeners) l();
}

/** The notation in use: the chosen one, unless the build does not allow it. */
export function currentKeyNotation(): KeyNotation {
  return chosen === "letter" && !letterAllowed ? DEFAULT_KEY_NOTATION : chosen;
}

/** Chooses how keys are shown, and remembers it in this browser. */
export function setKeyNotation(n: KeyNotation) {
  chosen = n;
  try {
    localStorage.setItem(STORAGE_KEY, n);
  } catch {
    // Kept for this page only.
  }
  notify();
}

/** Says whether this engine's build allows number-and-letter codes (from its library). */
export function allowLetterCodes(allowed: boolean) {
  if (allowed === letterAllowed) return;
  letterAllowed = allowed;
  notify();
}

/** The notations this build offers. */
export function offeredKeyNotations(): { value: KeyNotation; label: string }[] {
  return KEY_NOTATIONS.filter((n) => n.value !== "letter" || letterAllowed);
}

function subscribe(l: () => void) {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
}

/** The notation in use; re-renders when it changes. */
export function useKeyNotation(): KeyNotation {
  return useSyncExternalStore(subscribe, currentKeyNotation, currentKeyNotation);
}

/** Whether this build offers number-and-letter codes; re-renders when that is learnt. */
export function useLetterCodesAllowed(): boolean {
  return useSyncExternalStore(
    subscribe,
    () => letterAllowed,
    () => letterAllowed,
  );
}

/** Forgets the choice and the build's answer (tests). */
export function resetKeyNotation() {
  chosen = DEFAULT_KEY_NOTATION;
  letterAllowed = false;
  try {
    localStorage.removeItem(STORAGE_KEY);
  } catch {
    // Nothing kept.
  }
  notify();
}
