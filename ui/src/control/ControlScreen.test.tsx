import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { find, recordedLibrary, recordedVisuals } from "../test/recording.ts";
import { fakeClient, renderApp } from "../test/render-app.tsx";

const planned = Object.values(recordedVisuals.transitions.planned)[0];
if (!planned) throw new Error("no planned transition recorded");

/** A recorded status whose next transition is the recorded planned one. */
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
    async getLibrary() {
      return recordedLibrary;
    },
  });

test("the shortlist offers Take for each song the DJ also considered", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  const next = screen.getByRole("region", { name: "Next" });
  const takes = await within(next).findAllByRole("button", { name: /^Take / });
  expect(takes).toHaveLength(planned.shortlist.filter((x) => !x.chosen).length);
  expect(within(next).getByText(/^why: /)).toBeInTheDocument();
  await userEvent.click(takes[0] as HTMLElement);
  const other = planned.shortlist.find((x) => !x.chosen);
  expect(c.sent).toContainEqual({ kind: "take", track: other?.track });
});

test("the Next panel names each song title over artist, the whole name in a tooltip", async () => {
  const long = {
    ...recordedLibrary,
    tracks: recordedLibrary.tracks.map((t, i) => ({
      ...t,
      title: `The Grand Long Title Of Song Number ${i} (Extended Club Mix)`,
      artist: "Fixture Ensemble",
    })),
  };
  const c = fakeClient({
    async getTransition(id) {
      return id === planned.id ? planned : null;
    },
    async getTrack(id) {
      return recordedVisuals.tracks[id]?.detail ?? null;
    },
    async getLibrary() {
      return long;
    },
  });
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  const next = screen.getByRole("region", { name: "Next" });
  const takes = await within(next).findAllByRole("button", {
    name: /^Take Fixture Ensemble – The Grand/,
  });
  expect(takes.length).toBeGreaterThan(0);
  const named = next.querySelectorAll('[title^="Fixture Ensemble – The Grand Long Title"]');
  expect(named.length).toBe(takes.length);
  for (const n of named) {
    expect(n.firstElementChild?.textContent).toMatch(/^The Grand Long Title/);
    expect(n.lastElementChild?.textContent).toBe("Fixture Ensemble");
  }
});

test("Not this one, a technique, and the keys", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  // Not this one and Technique sit beside Skip, over the show (SH-06).
  const steer = screen.getByRole("group", { name: "Steer" });
  await userEvent.click(within(steer).getByRole("button", { name: /Not this one/ }));
  expect(c.sent).toContainEqual({ kind: "veto" });
  const technique = within(steer).getByRole("button", { name: /Technique/ });
  await waitFor(() => expect(technique).toBeEnabled());
  await userEvent.click(technique);
  const menu = screen.getByRole("group", { name: "Techniques" });
  await userEvent.click(within(menu).getByRole("button", { name: /Crossfade/ }));
  expect(c.sent).toContainEqual({ kind: "technique", template: "plain_crossfade" });
  expect(screen.queryByRole("group", { name: "Techniques" })).toBeNull();
  // Keys do nothing while a field has focus; outside one they act.
  (document.activeElement as HTMLElement | null)?.blur();
  await userEvent.keyboard("s");
  expect(c.sent.filter((x) => JSON.stringify(x) === JSON.stringify({ kind: "skip" }))).toHaveLength(
    1,
  );
  await userEvent.keyboard("n");
  expect(c.sent.filter((x) => JSON.stringify(x) === JSON.stringify({ kind: "veto" }))).toHaveLength(
    2,
  );
});

test("search the library and request a song; / focuses the search", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  await userEvent.keyboard("/");
  const search = screen.getByRole("textbox", { name: "Search the library" });
  expect(search).toHaveFocus();
  await userEvent.type(search, "hiphop");
  const found = await screen.findByRole("list", { name: "Found" });
  await userEvent.click(within(found).getByRole("button", { name: "Next" }));
  const hiphop = recordedLibrary.tracks.find((t) => t.name.startsWith("hiphop"));
  expect(c.sent).toContainEqual({ kind: "play_next", track: hiphop?.id });
  // Typing does not trigger the keys.
  expect(c.sent).not.toContainEqual({ kind: "skip" });
});
