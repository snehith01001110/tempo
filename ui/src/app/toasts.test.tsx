import { render, screen } from "@testing-library/react";
import { useEffect } from "react";
import { ToastProvider, ToastsAbove, useToasts } from "./toasts.tsx";

function Pusher() {
  const push = useToasts();
  useEffect(() => push({ title: "Skip", detail: "skipping" }), [push]);
  return null;
}

test("over the show the toasts stack above the rate card, and in the corner with a sheet open", () => {
  const { rerender } = render(
    <ToastProvider>
      <div data-testid="column">
        <ToastsAbove active />
        <section aria-label="Rate the transition" />
      </div>
      <Pusher />
    </ToastProvider>,
  );
  // One region: the one in the column, not the fixed corner's as well.
  const regions = screen.getAllByRole("log", { name: "Notifications" });
  expect(regions).toHaveLength(1);
  expect(screen.getByTestId("column")).toContainElement(regions[0] ?? null);
  expect(regions[0]).toHaveTextContent("skipping");
  // A sheet open: the column's region gives the toasts back to the corner.
  rerender(
    <ToastProvider>
      <div data-testid="column">
        <ToastsAbove active={false} />
        <section aria-label="Rate the transition" />
      </div>
      <Pusher />
    </ToastProvider>,
  );
  const corner = screen.getAllByRole("log", { name: "Notifications" });
  expect(corner).toHaveLength(1);
  expect(screen.getByTestId("column")).not.toContainElement(corner[0] ?? null);
  expect(corner[0]).toHaveTextContent("skipping");
});
