// The views as sheets over the show (SH-08): they open over the running show without
// remounting it, close with Escape (even from the library's search box), Close, the dimmed
// show or the browser's hash; the steering controls and their keys rest under a sheet.
import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { PERSONAL_BUILD_LABEL } from "../screens/health/Health.tsx";
import { recordedLibrary } from "../test/recording.ts";
import { fakeClient, renderApp } from "../test/render-app.tsx";
import { status } from "../test/status.ts";
import { sheetOf } from "./Sheet.tsx";

afterEach(() => {
  window.location.hash = "";
});

const setHash = (h: string) =>
  act(() => {
    window.location.hash = h;
    window.dispatchEvent(new HashChangeEvent("hashchange"));
  });

test("only the three views are sheets", () => {
  expect(["now", "library", "log", "health", "display"].map(sheetOf)).toEqual([
    null,
    "library",
    "log",
    "health",
    null,
  ]);
});

test("a sheet opens over the show, which stays mounted, and Escape closes it", async () => {
  const client = fakeClient({ getLibrary: async () => recordedLibrary });
  const { socket, container } = renderApp(client);
  act(() => socket().send(status()));
  const stage = container.querySelector("[data-bar]");
  expect(stage).not.toBeNull();
  expect(screen.getByRole("button", { name: /^Skip/ })).toBeInTheDocument();

  setHash("#/library");
  const sheet = await screen.findByRole("dialog", { name: "Library" });
  // The same show, not a new one: the scene keeps running behind the sheet.
  expect(container.querySelector("[data-bar]")).toBe(stage);
  expect(screen.getByRole("region", { name: "Now playing" })).toBeInTheDocument();
  // The focus is in the sheet; the steering controls are not drawn under it.
  expect(sheet).toHaveFocus();
  expect(screen.queryByRole("button", { name: /^Skip/ })).toBeNull();
  expect(screen.queryByRole("complementary", { name: "Next and requests" })).toBeNull();

  // Escape closes it, even while typing in its search box.
  await userEvent.type(within(sheet).getByRole("textbox", { name: "Search the library" }), "hip");
  await userEvent.keyboard("{Escape}");
  expect(window.location.hash).toBe("#/");
  setHash("#/");
  expect(screen.queryByRole("dialog", { name: "Library" })).toBeNull();
  expect(container.querySelector("[data-bar]")).toBe(stage);
  expect(screen.getByRole("button", { name: /^Skip/ })).toBeInTheDocument();
});

test("L opens and closes the library; Close and the dimmed show close a sheet", async () => {
  const { socket, container } = renderApp(fakeClient({ getLibrary: async () => recordedLibrary }));
  act(() => socket().send(status()));
  await userEvent.keyboard("l");
  expect(window.location.hash).toBe("#/library");
  setHash("#/library");
  await screen.findByRole("dialog", { name: "Library" });
  // Out of the search box, L again closes it.
  await userEvent.keyboard("L");
  expect(window.location.hash).toBe("#/");

  setHash("#/log");
  const log = await screen.findByRole("dialog", { name: "Set log" });
  await userEvent.click(within(log).getByRole("button", { name: /^Close/ }));
  expect(window.location.hash).toBe("#/");

  setHash("#/health");
  await screen.findByRole("dialog", { name: "Health" });
  const scrim = container.querySelector("[data-sheet]")?.previousElementSibling;
  if (!(scrim instanceof HTMLElement)) throw new Error("no scrim");
  await userEvent.click(scrim);
  expect(window.location.hash).toBe("#/");
});

test("under a sheet the steering keys rest; ? and F still answer", async () => {
  const client = fakeClient({ getLibrary: async () => recordedLibrary });
  window.location.hash = "#/log";
  const { socket } = renderApp(client);
  act(() => socket().send(status()));
  await screen.findByRole("dialog", { name: "Set log" });
  await userEvent.keyboard("snt1");
  expect(client.sent).toEqual([]);
  await userEvent.keyboard("?");
  expect(screen.getByRole("dialog", { name: "Keys" })).toBeInTheDocument();
  // Escape closes the keys first, then the sheet.
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByRole("dialog", { name: "Keys" })).toBeNull();
  expect(window.location.hash).toBe("#/log");
  await userEvent.keyboard("{Escape}");
  expect(window.location.hash).toBe("#/");
});

test("a sheet opens over a still state too (Health with no music)", async () => {
  window.location.hash = "#/health";
  const { socket } = renderApp();
  act(() =>
    socket().send(
      status({
        playing: null,
        library: {
          folder: null,
          state: "empty",
          pending: null,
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
  const sheet = screen.getByRole("dialog", { name: "Health" });
  expect(within(sheet).getByRole("region", { name: "Licences" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Choose a music folder" })).toBeInTheDocument();
  // The sellable build says nothing about its build.
  expect(within(sheet).queryByText(PERSONAL_BUILD_LABEL)).toBeNull();
});

// The personal app (ADR 0024): Health names the build that must never be given away.
test("Health names the personal build", async () => {
  window.location.hash = "#/health";
  const client = fakeClient({
    getLibrary: async () => ({ ...recordedLibrary, personal_build: true }),
  });
  const { socket } = renderApp(client);
  act(() => socket().send(status()));
  const sheet = screen.getByRole("dialog", { name: "Health" });
  expect(await within(sheet).findByText(PERSONAL_BUILD_LABEL)).toBeInTheDocument();
});
