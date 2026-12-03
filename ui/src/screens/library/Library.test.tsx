import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { LibraryTrack, LibraryView } from "../../api/types.gen.ts";
import { recordedLibrary, recordedVisuals } from "../../test/recording.ts";
import { fakeClient, renderApp } from "../../test/render-app.tsx";
import { status } from "../../test/status.ts";
import { filterSort, ROW_PX } from "./Library.tsx";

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
          work: [],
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
