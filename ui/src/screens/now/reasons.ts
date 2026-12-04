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
  vocal_safe_blend: [
    "vocals_clash",
    "off_beat",
    "too_long",
    "keys_clash",
    "level_dipped",
    "bass_muddy",
  ],
  part_swap: ["off_beat", "level_dipped", "keys_clash", "vocals_clash", "too_long", "bass_muddy"],
  drums_bridge: ["level_dipped", "off_beat", "too_long", "wrong_moment", "too_plain", "bass_muddy"],
  acapella_bridge: [
    "level_dipped",
    "keys_clash",
    "off_beat",
    "vocals_clash",
    "wrong_moment",
    "too_long",
  ],
  mashup_passage: [
    "keys_clash",
    "vocals_clash",
    "off_beat",
    "too_long",
    "level_dipped",
    "wrong_moment",
  ],
  half_double_time: [
    "off_beat",
    "bass_muddy",
    "keys_clash",
    "too_long",
    "level_dipped",
    "wrong_moment",
  ],
  tease_recall: [
    "wrong_moment",
    "off_beat",
    "keys_clash",
    "vocals_clash",
    "level_dipped",
    "too_long",
  ],
  loop_in: ["off_beat", "too_plain", "level_dipped", "bass_muddy", "too_long", "wrong_moment"],
  echo_hold: [
    "too_abrupt",
    "level_jumped",
    "wrong_moment",
    "cut_good_part",
    "too_long",
    "too_busy",
  ],
  reverb_wash: [
    "too_abrupt",
    "level_jumped",
    "wrong_moment",
    "cut_good_part",
    "too_busy",
    "too_plain",
  ],
  roll_drop: [
    "too_abrupt",
    "level_jumped",
    "off_beat",
    "wrong_moment",
    "cut_good_part",
    "too_busy",
  ],
  drop_swap: [
    "too_abrupt",
    "level_jumped",
    "wrong_moment",
    "cut_good_part",
    "off_beat",
    "wrong_song",
  ],
  double_drop: ["too_busy", "keys_clash", "off_beat", "bass_muddy", "level_jumped", "too_long"],
  reset: ["too_abrupt", "level_dipped", "wrong_moment", "cut_good_part", "too_busy", "wrong_song"],
};

/** How many reasons are shown before "More". */
export const FIRST_REASONS = 6;

/** How many of the six shown first come from the technique (the rest from the host's habits). */
const FROM_TECHNIQUE = 4;

/**
 * Every reason for a verdict, the most relevant first: four chosen for the technique, then the
 * ones this host picks most (`picked`: counts by reason), then the rest in their usual order.
 */
export function reasonsFor(
  verdict: Verdict,
  template: TemplateKind,
  picked: Partial<Record<Reason, number>> = {},
): Reason[] {
  const all =
    verdict === "up"
      ? UP
      : [...FIRST_DOWN[template], ...DOWN.filter((r) => !FIRST_DOWN[template].includes(r))];
  if (verdict === "up") {
    return [...all].sort(
      (a, b) => (picked[b] ?? 0) - (picked[a] ?? 0) || all.indexOf(a) - all.indexOf(b),
    );
  }
  const head = all.slice(0, FROM_TECHNIQUE);
  const habits = all
    .filter((r) => !head.includes(r) && (picked[r] ?? 0) > 0)
    .sort((a, b) => (picked[b] ?? 0) - (picked[a] ?? 0) || all.indexOf(a) - all.indexOf(b));
  return [...head, ...habits, ...all.filter((r) => !head.includes(r) && !habits.includes(r))];
}

const KEY = "dj.reasons.picked";

/** The host's reason counts in this browser (a convenience; never needed). */
export function loadPicked(): Partial<Record<Reason, number>> {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<Record<Reason, number>>;
  } catch {
    return {};
  }
}

export function notePicked(r: Reason) {
  try {
    const p = loadPicked();
    p[r] = (p[r] ?? 0) + 1;
    localStorage.setItem(KEY, JSON.stringify(p));
  } catch {
    // Ordering falls back to the technique's.
  }
}
