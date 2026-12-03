import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { LibraryTrack, LibraryView } from "../../api/types.gen.ts";
import { resetKeyNotation } from "../../design/keys.ts";
import { recordedLibrary, recordedVisuals } from "../../test/recording.ts";
import { fakeClient, renderApp } from "../../test/render-app.tsx";
import { status } from "../../test/status.ts";
import { filterSort, ROW_PX } from "./Library.tsx";

afterEach(resetKeyNotation);

const many = (n: number): LibraryView => ({
  ...recordedLibrary,
  tracks: Array.from({ length: n }, (_, i) => ({
    ...(recordedLibrary.tracks[0] as LibraryTrack),
    id: `id-${i}`,
    name: `song ${String(i).padStart(5, "0")}`,
    bpm: 80 + (i % 90),
  })),
});

test("search and sort", () => {
  const t = recordedLibrary.tracks;
  expect(filterSort(t, "hip", "name", true).map((x) => x.name)).toEqual(["hiphop_85"]);
  const byBpm = filterSort(t, "", "bpm", false).map((x) => x.bpm);
  expect(byBpm).toEqual([...byBpm].sort((a, b) => (b ?? 0) - (a ?? 0)));
});

test("5 000 songs: only the rows in view are mounted; a request goes out", async () => {
  window.location.hash = "#/library";
  const c = fakeClient({ getLibrary: async () => many(5000) });
  const { socket } = renderApp(c);
  act(() => socket().send(status()));
  const list = await screen.findByRole("list", { name: "Songs" });
  const rows = within(list).getAllByRole("listitem");
  // jsdom has no layout: the list falls back to a 600 px window.
  expect(rows.length).toBeLessThanOrEqual(Math.ceil(600 / ROW_PX) + 16);
  expect(screen.getByText("5000 playable tracks")).toBeInTheDocument();
  await userEvent.click(within(list).getByRole("button", { name: "Play song 00000 next" }));
  expect(c.sent).toContainEqual({ kind: "play_next", track: "id-0" });
  await userEvent.type(screen.getByRole("textbox", { name: "Search the library" }), "04999");
  expect(screen.getByText("1 of 5000 playable tracks")).toBeInTheDocument();
  window.location.hash = "";
});

// SH-08: each row says what it can be mixed with and whether it has stems (from its detail,
// fetched for the rows in view only); one quiet line counts what is still being analysed.
test("rows in the sheet: mixing, stems, the strip; the quiet line counts the analysis", async () => {
  window.location.hash = "#/library";
  const asked: string[] = [];
  const c = fakeClient({
    getLibrary: async () => recordedLibrary,
    getTrack: async (id) => {
      asked.push(id);
      return recordedVisuals.tracks[id]?.detail ?? null;
    },
  });
  const { socket } = renderApp(c);
  act(() =>
    socket().send(
      status({
        library: {
          folder: "/m",
          state: "analysing",
          pending: 12,
          message: null,
          without_beat_model: 0,
          pool: null,
          starts_after: null,
          starts_in_s: null,
          work: [],
          stems: null,
        },
      }),
    ),
  );
  const sheet = await screen.findByRole("dialog", { name: "Library" });
  expect(
    within(sheet).getByText("4 playable tracks · 12 still being analysed"),
  ).toBeInTheDocument();
  const list = within(sheet).getByRole("list", { name: "Songs" });
  const row = within(list)
    .getAllByRole("listitem")
    .find((li) => li.textContent?.includes("hiphop_85"));
  if (!row) throw new Error("no hiphop_85 row");
  const hip = recordedLibrary.tracks.find((t) => t.name === "hiphop_85");
  expect(row).toHaveTextContent(
    {
      full: "any technique",
      unsynced_only: "no beat-matching",
      plain_crossfade_only: "crossfade only",
    }[hip?.capability ?? "full"],
  );
  // Stems: "—" until the detail arrives, then what it says (no stems are separated yet).
  await within(row).findByText("no");
  expect(row.querySelector("canvas")).not.toBeNull();
  // The songs in view were asked for (the show asks for the playing song on its own).
  expect(recordedLibrary.tracks.every((t) => asked.includes(t.id))).toBe(true);
  window.location.hash = "";
});

// RL-04: keys as names and Open Key codes by default; the setting changes every row; the
// number-and-letter codes are offered only when the engine's build allows them.
test("the key notation setting", async () => {
  window.location.hash = "#/library";
  const lib = (letter: boolean): LibraryView => ({ ...recordedLibrary, letter_key_codes: letter });
  const c = fakeClient({ getLibrary: async () => lib(false) });
  const first = renderApp(c);
  act(() => first.socket().send(status()));
  let sheet = await screen.findByRole("dialog", { name: "Library" });
  const am = recordedLibrary.tracks.find((t) => t.key === "Am");
  if (!am?.key_code) throw new Error("no A minor track in the recording");
  const row = () => {
    const r = within(within(sheet).getByRole("list", { name: "Songs" }))
      .getAllByRole("listitem")
      .find((li) => li.textContent?.includes(am.name));
    if (!r) throw new Error("no row");
    return r;
  };
  expect(row()).toHaveTextContent(`Am · ${am.key_code}`);
  const select = within(sheet).getByRole("combobox", { name: "Show keys as" });
  expect(within(select).queryByRole("option", { name: /8A/ })).toBeNull();
  await userEvent.selectOptions(select, "names");
  expect(row()).not.toHaveTextContent(am.key_code);
  await userEvent.selectOptions(select, "open_key");
  expect(row()).toHaveTextContent(am.key_code);
  expect(row()).not.toHaveTextContent("Am ·");
  first.unmount();

  // A build that allows them (the personal build).
  const second = renderApp(fakeClient({ getLibrary: async () => lib(true) }));
  act(() => second.socket().send(status()));
  sheet = await screen.findByRole("dialog", { name: "Library" });
  const offered = await within(sheet).findByRole("option", { name: /8A/ });
  await userEvent.selectOptions(
    within(sheet).getByRole("combobox", { name: "Show keys as" }),
    offered,
  );
  expect(row()).toHaveTextContent("8A");
  second.unmount();
  window.location.hash = "";
});
