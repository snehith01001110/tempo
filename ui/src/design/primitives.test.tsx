import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Kit } from "./Kit.tsx";
import { Banner, Button, Meter, ProgressBar, ToastRegion } from "./primitives.tsx";

test("a pending button is busy and cannot be pressed", async () => {
  const onClick = vi.fn();
  const { rerender } = render(
    <Button pending onClick={onClick}>
      Skip
    </Button>,
  );
  const button = screen.getByRole("button", { name: "Skip" });
  expect(button).toBeDisabled();
  expect(button).toHaveAttribute("aria-busy", "true");
  await userEvent.click(button);
  expect(onClick).not.toHaveBeenCalled();
  rerender(<Button onClick={onClick}>Skip</Button>);
  await userEvent.click(screen.getByRole("button", { name: "Skip" }));
  expect(onClick).toHaveBeenCalledOnce();
  expect(screen.getByRole("button", { name: "Skip" })).not.toHaveAttribute("aria-busy");
});

test("meters and progress bars expose their values and clamp", () => {
  render(
    <>
      <Meter label="ring" value={150} max={100} />
      <ProgressBar label="track" value={83} max={372} valueText="1:23 of 6:12" />
      <ProgressBar label="unknown" value={null} max={372} />
    </>,
  );
  const meter = screen.getByRole("meter", { name: "ring" });
  expect(meter).toHaveAttribute("aria-valuenow", "150");
  expect(meter.firstElementChild).toHaveStyle({ width: "100%" });
  expect(screen.getByRole("progressbar", { name: "track" })).toHaveAttribute(
    "aria-valuetext",
    "1:23 of 6:12",
  );
  expect(screen.getByRole("progressbar", { name: "unknown" })).not.toHaveAttribute("aria-valuenow");
});

test("urgent banners interrupt; others are polite", () => {
  render(
    <>
      <Banner tone="danger">lost</Banner>
      <Banner>connecting</Banner>
    </>,
  );
  expect(screen.getByRole("alert")).toHaveTextContent("lost");
  expect(screen.getByRole("status")).toHaveTextContent("connecting");
});

test("toasts can be dismissed", async () => {
  const onDismiss = vi.fn();
  render(<ToastRegion toasts={[{ id: "t1", title: "Skipping" }]} onDismiss={onDismiss} />);
  await userEvent.click(screen.getByRole("button", { name: "Dismiss" }));
  expect(onDismiss).toHaveBeenCalledWith("t1");
});

test("the kit renders every primitive", () => {
  render(<Kit />);
  expect(screen.getAllByRole("button").length).toBeGreaterThanOrEqual(6);
  expect(screen.getAllByRole("meter")).toHaveLength(4);
  expect(screen.getAllByRole("progressbar")).toHaveLength(2);
  expect(screen.getAllByRole("alert")).toHaveLength(2);
});

test("a badge's tone class is applied together with the badge class", async () => {
  const { Badge } = await import("./primitives.tsx");
  render(<Badge tone="ok">live</Badge>);
  const badge = screen.getByText("live");
  expect(badge.className).toMatch(/badge/);
  expect(badge.className).toMatch(/tone-ok/);
});
