// The controls over the show by keyboard (SH-06, section 2.5), on the recorded set: every key
// acts, none acts while typing, and the `?` sheet lists them.
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { find, recordedVisuals } from "../test/recording.ts";
import { fakeClient, renderApp } from "../test/render-app.tsx";
import { KEYS, STYLE_SETTLE_MS, styleWords } from "./ShowControls.tsx";

const planned = Object.values(recordedVisuals.transitions.planned)[0];
if (!planned) throw new Error("no planned transition recorded");

const status = () => {
  const s = find(
    (x) => x.upcoming.length > 0 && x.playing?.position_s != null && x.transition === null,
  );
  const up = s.upcoming[0];
  if (!up) throw new Error("no upcoming");
  return {
    ...s,
    upcoming: [{ ...up, id: planned.id, recipe: planned.recipe }, ...s.upcoming.slice(1)],
  };
};

const client = () =>
  fakeClient({
    async getTransition(id) {
      return id === planned.id ? planned : null;
    },
    async getTrack(id) {
      return recordedVisuals.tracks[id]?.detail ?? null;
    },
  });

afterEach(() => {
  window.location.hash = "";
});

test("1 to 3 take the songs also considered, in the order the Next panel lists them", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  const others = planned.shortlist.filter((x) => !x.chosen);
  await within(screen.getByRole("region", { name: "Next" })).findAllByRole("button", {
    name: /^Take /,
  });
  await userEvent.keyboard("1");
  expect(c.sent).toContainEqual({ kind: "take", track: others[0]?.track });
  // A number with no song behind it does nothing.
  const before = c.sent.length;
  await userEvent.keyboard(String(Math.min(3, others.length + 1)));
  if (others.length < 3) expect(c.sent).toHaveLength(before);
});

test("T opens the techniques and Escape closes them; ? opens the keys and Escape closes them", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  const steer = screen.getByRole("group", { name: "Steer" });
  await waitFor(() =>
    expect(within(steer).getByRole("button", { name: /Technique/ })).toBeEnabled(),
  );
  await userEvent.keyboard("t");
  const menu = screen.getByRole("group", { name: "Techniques" });
  // The first technique has the focus, so Enter chooses it.
  expect(within(menu).getAllByRole("button")[0]).toHaveFocus();
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("group", { name: "Techniques" })).toBeNull();

  await userEvent.keyboard("?");
  const sheet = screen.getByRole("dialog", { name: "Keys" });
  for (const k of KEYS) expect(sheet).toHaveTextContent(k.does);
  expect(within(sheet).getByRole("button", { name: /Close/ })).toHaveFocus();
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("dialog", { name: "Keys" })).toBeNull();
});

test("no key acts while the search box has the focus", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  await userEvent.keyboard("/");
  const search = screen.getByRole("textbox", { name: "Search the library" });
  expect(search).toHaveFocus();
  await userEvent.type(search, "snt1?lf");
  expect(c.sent).toEqual([]);
  expect(screen.queryByRole("dialog", { name: "Keys" })).toBeNull();
  expect(screen.queryByRole("group", { name: "Techniques" })).toBeNull();
  expect(window.location.hash).not.toBe("#/library");
  expect(search).toHaveValue("snt1?lf");
});

test("L opens the library; S and N steer", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  await userEvent.keyboard("s");
  await userEvent.keyboard("n");
  expect(c.sent).toEqual([{ kind: "skip" }, { kind: "veto" }]);
  await userEvent.keyboard("l");
  expect(window.location.hash).toBe("#/library");
});

/** A style command among those sent. */
const isStyle = (x: unknown) =>
  typeof x === "object" && x !== null && "kind" in x && x.kind === "style";

test("the style slider shows the set's style and sends a new one once keys settle; letters still steer", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send({ ...status(), style: 0.5 }));
  const slider = await screen.findByRole("slider", { name: "Style" });
  expect(slider).toHaveValue("0.5");
  expect(slider).toHaveAttribute("aria-valuetext", "0.50, between regular and funky");
  expect(slider.closest("div")).toHaveTextContent("0.50");
  slider.focus();
  // Two arrow presses (jsdom moves no slider by keys: the change events they make).
  fireEvent.change(slider, { target: { value: "0.55" } });
  fireEvent.change(slider, { target: { value: "0.6" } });
  // Not yet: keys settle before the style is sent (each send replans).
  expect(c.sent.filter(isStyle)).toEqual([]);
  expect(slider.closest("div")).toHaveTextContent("0.60");
  await waitFor(() => expect(c.sent).toContainEqual({ kind: "style", value: 0.6 }), {
    timeout: 3000,
  });
  expect(c.sent.filter(isStyle)).toHaveLength(1);
  // The slider takes arrows only: S still skips while it has the focus.
  await userEvent.keyboard("s");
  expect(c.sent).toContainEqual({ kind: "skip" });
  // The status says the new style: the slider shows it.
  act(() => socket().send({ ...status(), style: 0.6 }));
  expect(slider).toHaveValue("0.6");
});

test("a drag sends the style once, when it is let go", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send({ ...status(), style: 0.5 }));
  const slider = await screen.findByRole("slider", { name: "Style" });
  fireEvent.pointerDown(slider);
  fireEvent.change(slider, { target: { value: "0.7" } });
  fireEvent.change(slider, { target: { value: "0.85" } });
  await new Promise((r) => setTimeout(r, STYLE_SETTLE_MS + 100));
  expect(c.sent.filter(isStyle)).toEqual([]);
  fireEvent.pointerUp(slider);
  await waitFor(() => expect(c.sent.filter(isStyle)).toEqual([{ kind: "style", value: 0.85 }]));
});

test("the style in words: the ends and the middle; no set, no number", () => {
  expect(styleWords(0)).toBe("0.00, regular");
  expect(styleWords(0.5)).toBe("0.50, between regular and funky");
  expect(styleWords(1)).toBe("1.00, funky");
  expect(styleWords(null)).toBe("no set playing");
});
