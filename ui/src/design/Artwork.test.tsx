import { fireEvent, render, screen } from "@testing-library/react";
import { Artwork, camelotHue } from "./Artwork.tsx";

test("the tile's hue follows the Camelot wheel", () => {
  expect(camelotHue("1A")).toBe(0);
  expect(camelotHue("8B")).toBe(210);
  expect(camelotHue("12A")).toBe(330);
  expect(camelotHue(null)).toBeNull();
  expect(camelotHue("13A")).toBeNull();
});

test("a cover, and the tile when it fails to load", () => {
  const { container } = render(<Artwork id="abc" camelot="8A" />);
  const img = container.querySelector("img");
  expect(img).toHaveAttribute("src", "/v1/tracks/abc/art");
  if (img) fireEvent.error(img);
  expect(screen.getByRole("img", { name: "No cover; key 8A" })).toHaveTextContent("8A");
});

test("no cover and no key: a plain tile, no dash", () => {
  render(<Artwork id="x" camelot={null} art={false} />);
  expect(screen.getByRole("img", { name: "No cover" })).toHaveTextContent("");
});

test("no cover to ask for: the tile at once, the same every time", () => {
  const a = render(<Artwork id="x" camelot="3B" art={false} />);
  const first = a.getByTestId("art-tile").getAttribute("style");
  a.unmount();
  const b = render(<Artwork id="x" camelot="3B" art={false} />);
  expect(b.getByTestId("art-tile").getAttribute("style")).toBe(first);
  expect(b.container.querySelector("img")).toBeNull();
});
