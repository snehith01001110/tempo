import { act, screen, within } from "@testing-library/react";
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

/** The show keeps the Next card on a panel one press away (SH-04). */
const openNext = () => userEvent.click(screen.getByRole("button", { name: /Next and requests/ }));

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
  await openNext();
  const next = screen.getByRole("region", { name: "Next" });
  const takes = await within(next).findAllByRole("button", { name: /^Take / });
  expect(takes).toHaveLength(planned.shortlist.filter((x) => !x.chosen).length);
  expect(within(next).getByText(/^why: /)).toBeInTheDocument();
  await userEvent.click(takes[0] as HTMLElement);
  const other = planned.shortlist.find((x) => !x.chosen);
  expect(c.sent).toContainEqual({ kind: "take", track: other?.track });
});

test("Not this one, a technique, and the keys", async () => {
  const c = client();
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  await openNext();
  const next = screen.getByRole("region", { name: "Next" });
  await userEvent.click(within(next).getByRole("button", { name: /Not this one/ }));
  expect(c.sent).toContainEqual({ kind: "veto" });
  const select = await within(next).findByRole("combobox", { name: "Technique" });
  await within(next).findByRole("option", { name: /Crossfade/ });
  await userEvent.selectOptions(select, "plain_crossfade");
  expect(c.sent).toContainEqual({ kind: "technique", template: "plain_crossfade" });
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
