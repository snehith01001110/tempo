import { render, screen } from "@testing-library/react";
import { App } from "./App.tsx";

test("shows the playing track from the engine", async () => {
  vi.spyOn(globalThis, "fetch").mockResolvedValue(
    new Response(JSON.stringify({ playing: { track: { name: "house_124_am" } } }), { status: 200 }),
  );
  render(<App />);
  expect(await screen.findByText("Now playing: house_124_am")).toBeInTheDocument();
});

test("says when the engine is unreachable", async () => {
  vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response("", { status: 503 }));
  render(<App />);
  expect(await screen.findByRole("alert")).toHaveTextContent("HTTP 503");
});
