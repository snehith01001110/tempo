import { fireEvent, render, screen } from "@testing-library/react";
import { Artwork, keyHue } from "./Artwork.tsx";

test("the tile's hue follows the circle of fifths", () => {
  expect(keyHue("6m")).toBe(0);
  expect(keyHue("1d")).toBe(210);
  expect(keyHue("5m")).toBe(330);
  // The same places written as number-and-letter codes.
  expect(keyHue("1A")).toBe(0);
  expect(keyHue("8B")).toBe(210);
  expect(keyHue(null)).toBeNull();
  expect(keyHue("13m")).toBeNull();
});

const am = { key: "Am", key_code: "1m" };

test("a cover, and the tile when it fails to load", () => {
  const { container } = render(<Artwork id="abc" musicKey={am} />);
  const img = container.querySelector("img");
  expect(img).toHaveAttribute("src", "/v1/tracks/abc/art");
  if (img) fireEvent.error(img);
  expect(screen.getByRole("img", { name: "No cover; key A minor · 1m" })).toHaveTextContent("1m");
});

test("the tile shows the key in the chosen notation", () => {
  const names = render(<Artwork id="a" musicKey={am} notation="names" art={false} />);
  expect(names.getByTestId("art-tile")).toHaveTextContent("Am");
  names.unmount();
  const letter = render(<Artwork id="a" musicKey={am} notation="letter" art={false} />);
  expect(letter.getByTestId("art-tile")).toHaveTextContent("8A");
  letter.unmount();
});

test("no cover and no key: a plain tile, no dash", () => {
  render(<Artwork id="x" art={false} />);
  expect(screen.getByRole("img", { name: "No cover" })).toHaveTextContent("");
});

test("no cover to ask for: the tile at once, the same every time", () => {
  const key = { key: "Db", key_code: "8d" };
  const a = render(<Artwork id="x" musicKey={key} art={false} />);
  const first = a.getByTestId("art-tile").getAttribute("style");
  a.unmount();
  const b = render(<Artwork id="x" musicKey={key} art={false} />);
  expect(b.getByTestId("art-tile").getAttribute("style")).toBe(first);
  expect(b.container.querySelector("img")).toBeNull();
});
