import { act, fireEvent, render, screen } from "@testing-library/react";
import { ClientProvider } from "../../app/deps.tsx";
import { fakeClient } from "../../test/render-app.tsx";
import { Licences } from "./Licences.tsx";

test("the licences are fetched and shown on demand", async () => {
  let calls = 0;
  const client = fakeClient({
    getLicences: async () => {
      calls++;
      return "THIRD-PARTY NOTICES\n\nreact 19.3.1";
    },
  });
  render(
    <ClientProvider client={client}>
      <Licences />
    </ClientProvider>,
  );
  const button = screen.getByRole("button", { name: "Show licences" });
  expect(button.getAttribute("aria-expanded")).toBe("false");
  expect(calls).toBe(0);
  await act(async () => fireEvent.click(button));
  expect(calls).toBe(1);
  expect(screen.getByLabelText("Third-party notices").textContent).toContain("react 19.3.1");
  expect(screen.getByRole("button", { name: "Hide licences" }).getAttribute("aria-expanded")).toBe(
    "true",
  );
});

test("a failed fetch says so", async () => {
  const client = fakeClient({ getLicences: async () => Promise.reject(new Error("down")) });
  render(
    <ClientProvider client={client}>
      <Licences />
    </ClientProvider>,
  );
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "Show licences" })));
  expect(screen.getByText(/did not send the licences/)).toBeTruthy();
});
