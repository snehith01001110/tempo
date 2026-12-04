import type { TemplateKind } from "../../api/types.gen.ts";

/**
 * How each transition technique is named on screen. A `Record` over the generated union: a
 * template added in the engine fails the type check here until it has a label.
 */
export const TEMPLATE_LABELS: Record<TemplateKind, string> = {
  blend_bass_swap: "Long blend, bass swap",
  quick_blend: "Quick blend",
  tempo_ramp_blend: "Tempo-ramp blend",
  echo_out: "Echo out",
  filter_fade: "Filter fade",
  cut_on_one: "Cut on the one",
  plain_crossfade: "Crossfade",
  vocal_safe_blend: "Vocal-safe blend",
  part_swap: "Part swap",
  drums_bridge: "Drums bridge",
  acapella_bridge: "Acapella bridge",
  mashup_passage: "Mashup passage",
  half_double_time: "Half and double time",
  tease_recall: "Tease and recall",
  loop_in: "Loop-in",
  echo_hold: "Echo hold into a drop",
  reverb_wash: "Reverb wash",
  roll_drop: "Roll into a drop",
  drop_swap: "Drop swap",
  double_drop: "Double drop",
  reset: "Reset",
};
