// Stems on screen (HU-22), the display's half: four stem lanes are drawn and labelled with
// their own colours, and in a mix each follows its stem gain. The engine's half (stem
// waveforms from the separation job) waits for TR-07.
import { render, screen } from "@testing-library/react";
import type { DeckView, TrackDetailView } from "../api/types.gen.ts";
import { mixerGain } from "./model.ts";
import { LaneLabels } from "./Solo.tsx";

test("stem lanes are labelled, vocals in its own colour", () => {
  const detail = {
    waveform: { key: "k", lanes: ["drums", "bass", "other", "vocals"] },
  } as unknown as TrackDetailView;
  render(<LaneLabels detail={detail} />);
  for (const name of ["DRUMS", "BASS", "OTHER", "VOCALS"]) {
    expect(screen.getByText(name)).toBeInTheDocument();
  }
  expect(screen.getByText("VOCALS").getAttribute("style")).toContain("--lane-vocals");
  expect(screen.getByText("DRUMS").getAttribute("style")).toContain("--lane-drums");
});

test("in a mix, a stem lane follows the fader times its stem gain", () => {
  const deck: DeckView = {
    track: "x",
    role: "outgoing",
    sources: null,
    warp: [],
    trim_db: 0,
    native_bpm: 124,
    played_bpm: 124,
    pitch_semitones: 0,
    lanes: [
      { param: "gain", points: [[0, 1]] },
      {
        param: "stem_vocals",
        points: [
          [10, 1],
          [20, 0],
        ],
      },
    ],
  };
  expect(mixerGain(deck, 5, "vocals")).toBe(1);
  expect(mixerGain(deck, 15, "vocals")).toBeCloseTo(0.5);
  expect(mixerGain(deck, 25, "vocals")).toBe(0);
  // Drums have no lane: the fader alone.
  expect(mixerGain(deck, 25, "drums")).toBe(1);
});
