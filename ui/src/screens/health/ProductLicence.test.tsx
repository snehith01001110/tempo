import { act, fireEvent, render, screen } from "@testing-library/react";
import type { LicenceAck, LicenceView } from "../../api/types.gen.ts";
import { ClientProvider } from "../../app/deps.tsx";
import { fakeClient } from "../../test/render-app.tsx";
import { licenceLine, ProductLicence } from "./ProductLicence.tsx";

const base: LicenceView = {
  checked: true,
  state: "trial",
  licensee: null,
  id: null,
  major: null,
  expires: null,
  trial_days_left: 14,
  problem: null,
};

function show(client: ReturnType<typeof fakeClient>) {
  return render(
    <ClientProvider client={client}>
      <ProductLicence />
    </ClientProvider>,
  );
}

test("a build without the licence check shows nothing about licences", async () => {
  const { container } = show(fakeClient());
  await act(async () => {});
  expect(container.textContent).toBe("");
});

test("an engine that does not answer shows nothing either", async () => {
  const { container } = show(
    fakeClient({ getLicence: async () => Promise.reject(new Error("down")) }),
  );
  await act(async () => {});
  expect(container.textContent).toBe("");
});

test("the trial's days, and a licence file added", async () => {
  const sent: string[] = [];
  const client = fakeClient({
    getLicence: async () => base,
    addLicence: async (text: string) => {
      sent.push(text);
      return {
        accepted: true,
        message: "licensed to A Buyer",
        licence: {
          ...base,
          state: "licensed",
          licensee: "A Buyer",
          id: "ORDER-1",
          major: 0,
          trial_days_left: null,
        },
      } satisfies LicenceAck;
    },
  });
  show(client);
  await act(async () => {});
  expect(screen.getByText("Trial: 14 days left.")).toBeTruthy();
  const input = screen.getByLabelText("Licence file") as HTMLInputElement;
  const file = new File(["-----BEGIN DJ LICENCE v1-----\n"], "licence.txt", {
    type: "text/plain",
  });
  await act(async () => {
    fireEvent.change(input, { target: { files: [file] } });
  });
  await act(async () => {});
  expect(sent).toEqual(["-----BEGIN DJ LICENCE v1-----\n"]);
  expect(screen.getByText("Licensed to A Buyer (version 0).")).toBeTruthy();
  expect(screen.getByRole("status").textContent).toBe("Added: licensed to A Buyer.");
});

test("a refused file says why and keeps the trial", async () => {
  const client = fakeClient({
    getLicence: async () => base,
    addLicence: async () => ({
      accepted: false,
      message: "the licence file was not accepted: this build has no licence keys",
      licence: base,
    }),
  });
  show(client);
  await act(async () => {});
  const input = screen.getByLabelText("Licence file") as HTMLInputElement;
  await act(async () => {
    fireEvent.change(input, { target: { files: [new File(["x"], "l.txt")] } });
  });
  await act(async () => {});
  expect(screen.getByRole("status").textContent).toContain("Not added:");
  expect(screen.getByText("Trial: 14 days left.")).toBeTruthy();
});

test("each state in a sentence", () => {
  expect(licenceLine({ ...base, trial_days_left: 1 })).toBe("Trial: 1 day left.");
  expect(licenceLine({ ...base, state: "ended", trial_days_left: null })).toContain(
    "trial has ended",
  );
  expect(
    licenceLine({
      ...base,
      state: "licensed",
      licensee: "B",
      major: 1,
      expires: "2027-12-03",
      trial_days_left: null,
    }),
  ).toBe("Licensed to B (version 1, valid until 2027-12-03).");
  expect(licenceLine({ ...base, checked: false, state: "off" })).toBe("");
});
