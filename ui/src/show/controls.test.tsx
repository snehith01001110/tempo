// The controls over the show appear, stay and fade (SH-06, section 2.5).
import { act, fireEvent, render, screen } from "@testing-library/react";
import { CONTROLS_FADE_MS, controlsShown, useControls } from "./controls.ts";

const none = { focused: false, stopped: false, banner: false, open: false };

test("shown for 3 s after the last input, then not", () => {
  expect(controlsShown(1000, 1000, none)).toBe(true);
  expect(controlsShown(1000, 1000 + CONTROLS_FADE_MS - 1, none)).toBe(true);
  expect(controlsShown(1000, 1000 + CONTROLS_FADE_MS, none)).toBe(false);
});

test("they stay while anything is focused, the set is stopped, a banner is up or a sheet is open", () => {
  const late = 1000 + 10 * CONTROLS_FADE_MS;
  expect(controlsShown(1000, late, { ...none, focused: true })).toBe(true);
  expect(controlsShown(1000, late, { ...none, stopped: true })).toBe(true);
  expect(controlsShown(1000, late, { ...none, banner: true })).toBe(true);
  expect(controlsShown(1000, late, { ...none, open: true })).toBe(true);
});

function Probe(p: { stopped?: boolean; banner?: boolean }) {
  const { shown } = useControls({
    stopped: p.stopped ?? false,
    banner: p.banner ?? false,
    open: false,
  });
  return (
    <div data-testid="controls" data-shown={shown}>
      <button type="button">Skip</button>
    </div>
  );
}

describe("in a page", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  const shown = () => screen.getByTestId("controls").dataset.shown;

  test("appear on mount, fade after 3 s, appear again on a pointer move or a key", () => {
    render(<Probe />);
    expect(shown()).toBe("true");
    act(() => vi.advanceTimersByTime(CONTROLS_FADE_MS + 10));
    expect(shown()).toBe("false");
    act(() => {
      fireEvent.pointerMove(window);
    });
    expect(shown()).toBe("true");
    act(() => vi.advanceTimersByTime(CONTROLS_FADE_MS + 10));
    expect(shown()).toBe("false");
    act(() => {
      fireEvent.keyDown(window, { key: "x" });
    });
    expect(shown()).toBe("true");
  });

  test("stay while a control has the focus, and fade once it leaves", () => {
    render(<Probe />);
    act(() => screen.getByRole("button", { name: "Skip" }).focus());
    act(() => vi.advanceTimersByTime(5 * CONTROLS_FADE_MS));
    expect(shown()).toBe("true");
    act(() => {
      screen.getByRole("button", { name: "Skip" }).blur();
      vi.advanceTimersByTime(1);
    });
    act(() => vi.advanceTimersByTime(CONTROLS_FADE_MS + 10));
    expect(shown()).toBe("false");
  });

  test("stay while the set is stopped or a banner is up", () => {
    const { rerender } = render(<Probe stopped />);
    act(() => vi.advanceTimersByTime(5 * CONTROLS_FADE_MS));
    expect(shown()).toBe("true");
    rerender(<Probe banner />);
    act(() => vi.advanceTimersByTime(5 * CONTROLS_FADE_MS));
    expect(shown()).toBe("true");
    rerender(<Probe />);
    expect(shown()).toBe("false");
  });
});
