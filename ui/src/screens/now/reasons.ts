import type { Reason, TemplateKind, Verdict } from "../../api/types.gen.ts";

/**
 * How each rating reason is named on screen. A `Record` over the generated union: a reason
 * added in the engine fails the type check here until it has a label.
 */
export const REASON_LABELS: Record<Reason, string> = {
  too_abrupt: "Too abrupt",
  too_long: "Too long",
  level_dipped: "Volume dipped",
  level_jumped: "Volume jumped",
  off_beat: "Off beat",
  keys_clash: "Keys clash",
  vocals_clash: "Vocals clash",
  bass_muddy: "Bass muddy",
  wrong_moment: "Wrong moment",
  cut_good_part: "Cut a good part",
  wrong_song: "Wrong next song",
  too_plain: "Too plain",
  too_busy: "Too busy",
  smooth: "Smooth",
  great_moment: "Great moment",
  great_song: "Great song choice",
  creative: "Creative",
  kept_energy: "Kept the energy",
};

const DOWN: Reason[] = [
  "too_abrupt",
  "too_long",
  "level_dipped",
  "level_jumped",
  "off_beat",
  "keys_clash",
  "vocals_clash",
  "bass_muddy",
  "wrong_moment",
  "cut_good_part",
  "wrong_song",
  "too_plain",
  "too_busy",
];
const UP: Reason[] = ["smooth", "great_moment", "great_song", "creative", "kept_energy"];

/** The down reasons shown first for each technique: what can go wrong with it. */
const FIRST_DOWN: Record<TemplateKind, Reason[]> = {
  blend_bass_swap: [
    "off_beat",
    "bass_muddy",
    "keys_clash",
    "vocals_clash",
    "too_long",
    "level_dipped",
  ],
  quick_blend: [
    "off_beat",
    "too_abrupt",
    "keys_clash",
    "bass_muddy",
    "level_jumped",
    "wrong_moment",
  ],
  tempo_ramp_blend: [
    "off_beat",
    "too_long",
    "keys_clash",
    "bass_muddy",
    "level_dipped",
    "wrong_moment",
  ],
  echo_out: [
    "level_dipped",
    "too_abrupt",
    "wrong_moment",
    "cut_good_part",
    "too_plain",
    "level_jumped",
  ],
  filter_fade: [
    "level_dipped",
    "too_long",
    "wrong_moment",
    "too_plain",
    "cut_good_part",
    "level_jumped",
  ],
  cut_on_one: [
    "too_abrupt",
    "level_jumped",
    "wrong_moment",
    "cut_good_part",
    "off_beat",
    "wrong_song",
  ],
  plain_crossfade: [
    "level_dipped",
    "off_beat",
    "too_plain",
    "wrong_moment",
    "keys_clash",
    "too_long",
  ],
};

/** How many reasons are shown before "More". */
export const FIRST_REASONS = 6;

/** Every reason for a verdict, the most relevant to the technique first. */
export function reasonsFor(verdict: Verdict, template: TemplateKind): Reason[] {
  if (verdict === "up") return UP;
  const first = FIRST_DOWN[template];
  return [...first, ...DOWN.filter((r) => !first.includes(r))];
}
