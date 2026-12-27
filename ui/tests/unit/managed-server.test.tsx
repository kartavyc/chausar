import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import type { ManagedOffer, ManagedServer } from "@/contracts";
import { choices, Report, reportOnly, Terms } from "@/features/billing/managed";

const offer: ManagedOffer = {
  id: "a",
  kind: "provision",
  target: {
    plan: "demo",
    location: "test-east",
    vcpus: 2,
    memory_mib: 4096,
    storage_gib: 80,
    idle_minutes: 15,
    wake_on_use: true,
  },
  due_now: { currency: "INR", minor: 123 },
  monthly: { currency: "INR", minor: 987 },
};
const m: ManagedServer = {
  generation: "slot",
  state: "vacant",
  offers: [offer],
  local: { host_owner: true },
};

it("keeps actual provider combinations and both exact charges together", () => {
  const other = {
    ...offer,
    id: "b",
    target: { ...offer.target, plan: "larger", location: "test-west", storage_gib: 160 },
  };
  expect(choices([offer, other], "larger", "test-east").available).toEqual([]);
  expect(choices([offer, other], "demo", "test-east").available).toEqual([offer]);
  const html = renderToStaticMarkup(<Terms offer={offer} />);
  for (const phrase of [
    "test-east",
    "80 GiB",
    "15 idle minutes",
    "Wake on use",
    "1.23 due now",
    "9.87 per month",
  ])
    expect(html).toContain(phrase);
});

it("does not show an accepted order as a running server or allow ambiguous orders to repeat", () => {
  expect(reportOnly(m)).toBeUndefined();
  for (const state of ["sending", "uncertain", "confirmed"] as const) {
    const server = {
      ...m,
      local: { host_owner: true, receipt: { id: "receipt", state, generation: "slot", offer } },
    };
    expect(reportOnly(server)).toBeTruthy();
    const html = renderToStaticMarkup(<Report server={server} />);
    expect(html).toContain("No managed server yet");
    expect(html).not.toContain("Running");
  }
  expect(reportOnly({ ...m, offers: [] })).toBeTruthy();
  expect(reportOnly({ ...m, local: { host_owner: false } })).toBeTruthy();
});

it("renders actual sleeping state and distinguishes unknown from zero usage", () => {
  const sleeping: ManagedServer = { ...m, state: "sleeping", current: offer.target, offers: [] };
  const text = (server: ManagedServer) => renderToStaticMarkup(<Report server={server} />);
  expect(text(sleeping)).toContain("Sleeping");
  expect(text(sleeping)).toContain("Not reported");
  expect(text({ ...sleeping, used_bytes: 0 })).toContain("0 B");
});
