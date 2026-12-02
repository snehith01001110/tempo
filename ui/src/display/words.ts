// Plain words for what the DJ does, shared by the display and the control screen.

import type { Cause, MixPoint, TemplateKind, TrackDetailView } from "../api/types.gen.ts";
import { TEMPLATE_LABELS } from "../screens/now/templates.ts";
import { barAt, sectionAt } from "./model.ts";

export const technique = (t: TemplateKind) => TEMPLATE_LABELS[t];

/** "bar 97, end of chorus" for where a song is left or entered. */
export function where(
  d: TrackDetailView | null | undefined,
  s: number,
  point: MixPoint | null | undefined,
  entering: boolean,
): string {
  const bar = point?.bar ?? barAt(d, s);
  const section = sectionAt(d, s);
  const extra = entering
    ? point?.drums_after
      ? "drums in"
      : point?.pitched_after
        ? "melody in"
        : section
    : section;
  return [bar === null ? null : `bar ${bar}`, extra].filter(Boolean).join(", ");
}

/** The label a transition's cause shows on the display, or null for the DJ's own choice. */
export function causeLabel(c: Cause): string | null {
  switch (c) {
    case "request":
      return "REQUEST";
    case "skip":
    case "sooner":
      return "SKIP";
    case "nudge":
      return "HOST PICK";
    case "dead_air":
      return "SKIP";
    default:
      return null;
  }
}
