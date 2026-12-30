import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Object as Obj } from "@/contracts";
import { eligible, offerPath, WriteOffer } from "@/features/money/offer";
import { Customers } from "@/features/money/customers";
import { SaleTrail } from "@/features/money/sale-trail";
import { offerRows, rowsReady, toLines } from "@/features/money/parts";
import { prefs } from "@/kit/prefs";

const { read, can } = vi.hoisted(() => ({ read: vi.fn(), can: vi.fn() }));
vi.mock("@/engine", () => ({ useOp: read, useWorkspace: () => ({ timezone: "Asia/Kolkata" }) }));
vi.mock("@/shell/role", () => ({ useCan: () => can, useMay: can }));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));

const sale: Obj = {
  type: "opportunity",
  id: "opp_1",
  workspace_id: "shop",
  title: "Fair stall",
  state: "proposal",
  version: 3,
  created_at: 1,
  updated_at: 2,
  archived: false,
  fields: { customer: "buyer", source: "Market day" },
};
afterEach(() => prefs.set((p) => ({ ...p, language: "en" })));

it("allows only an active opportunity for the exact business and buyer", () => {
  expect(eligible(sale, "buyer", "shop")).toBe(true);
  expect(eligible(sale, "other", "shop")).toBe(false);
  expect(eligible(sale, "buyer", "other")).toBe(false);
  for (const patch of [
    { archived: true },
    { merged_into: "buyer" },
    { state: "won" },
    { state: "lost" },
    { type: "lead" },
    { fields: {} },
  ])
    expect(eligible({ ...sale, ...patch }, "buyer", "shop")).toBe(false);
  expect(offerPath({ customer: "a&b", opportunity: "x+y", version: 17 })).toBe(
    "/money?tab=offers&offerFor=a%26b&opportunity=x%2By&revision=17",
  );
  expect(offerPath({ customer: "other" })).toBe("/money?tab=offers&offerFor=other");
});

it("offers a clear next step in both languages and hides it without permission", () => {
  const html = (record: Obj) => renderToStaticMarkup(<WriteOffer record={record} />);
  can.mockReturnValue(true);
  expect(html(sale)).toContain("Write an offer");
  expect(html({ ...sale, fields: {} })).toContain("Choose a customer");
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(html(sale)).toContain("प्रस्ताव लिखें");
  expect(html({ ...sale, state: "lost" })).toContain("मौका बंद है");
  can.mockImplementation((op: string) => op !== "money.offer_save");
  expect(html(sale)).toBe("");
});

it("keeps discounts, tax, service, codes and currency when removing and correcting lines", () => {
  const kept = {
    description: "Sign",
    unit_minor: 12499,
    qty: 2,
    discount_bps: 225,
    tax_bps: 1250,
    service: "signs",
    code: "091",
  };
  const rows = offerRows({
    ...sale,
    fields: { currency: "USD", lines: [{ ...kept, unit_minor: 1 }, kept] },
  }).slice(1);
  expect(rowsReady(rows)).toBe(true);
  expect(rows[0]!.unit).toEqual({ currency: "USD", minor: 12499 });
  rows[0]!.qty = "3";
  expect(toLines(rows)).toEqual([{ ...kept, qty: 3 }]);
  rows[0]!.tax = "wrong";
  expect(rowsReady(rows)).toBe(false);
});

it("follows the saved invoice and order back to one opportunity and stops on a moved source", () => {
  const invoice = {
    ...sale,
    id: "i",
    type: "invoice",
    fields: { number: "INV/1", customer: "buyer", order: "o" },
  };
  const records: Record<string, Obj> = {
    i: invoice,
    o: {
      ...sale,
      id: "o",
      type: "order",
      title: "ORD/7",
      fields: { number: "ORD/7", customer: "buyer", offer: "q" },
    },
    q: {
      ...sale,
      id: "q",
      type: "offer",
      title: "OFF/2",
      fields: { number: "OFF/2", customer: "buyer", opportunity: sale.id },
    },
    [sale.id]: sale,
  };
  read.mockImplementation((_, { id }: { id: string }) => ({ data: records[id] }));
  const view = () => renderToStaticMarkup(<SaleTrail record={invoice} />);
  expect(view()).toMatch(/ORD\/7.*OFF\/2.*Fair stall · Market day/);
  const receipt = { ...sale, type: "payment", fields: { customer: "buyer", invoices: ["i"] } };
  expect(renderToStaticMarkup(<SaleTrail record={receipt} />)).toMatch(/INV\/1.*Fair stall/);
  receipt.fields.invoices.push("another");
  expect(renderToStaticMarkup(<SaleTrail record={receipt} />)).toBe("");
  records[sale.id] = { ...sale, fields: { customer: "elsewhere" } };
  expect(view()).not.toContain("Fair stall");
  records.o = { ...records.o!, workspace_id: "elsewhere" };
  expect(view()).not.toContain("ORD/7");
  expect(view()).toContain("could not be verified");
});

it("keeps billed, cash after refunds and marketing separate in the same reporting period", () => {
  const figures = (minor: number, id: string) => ({ INR: { minor, currency: "INR", ids: [id] } });
  const none = { n: 0, ids: [] };
  can.mockReturnValue(true);
  read.mockClear();
  read.mockImplementation((op: string) => {
    if (op === "money.customer_economics")
      return {
        data: {
          won: { n: 2, ids: ["a", "b"] },
          first_paid: { n: 1, ids: ["a"] },
          cost_per_customer: { INR: 2500 },
          winning_spend: figures(5000, "poster"),
          kept: { before: none, stayed: none },
        },
      };
    if (op === "money.summary")
      return {
        data: {
          billed: figures(120000, "i"),
          credited: figures(10000, "cn"),
          received: figures(40000, "p"),
          refunded: figures(1000, "r"),
        },
      };
    return { data: op === "money.unit_economics" ? { by_service: [] } : [] };
  });
  const render = () => renderToStaticMarkup(<Customers />);
  const html = render();
  expect(html).toContain("Customers won: 2");
  expect(html).toContain("Customers who paid for the first time: 1");
  expect(html).toContain("Spent on marketing: ₹50");
  expect(html).toContain("₹25");
  expect(html).toContain("Net billed before tax: ₹1,100");
  expect(html).toContain("Cash after refunds: ₹390");
  expect(read.mock.calls.find(([op]) => op === "money.summary")?.[1]).toEqual(
    read.mock.calls.find(([op]) => op === "money.customer_economics")?.[1],
  );
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(render()).toContain("रिफ़ंड घटाकर मिली रकम: ₹390");
});
