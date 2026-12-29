import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Figure, Object as Obj, Receivables, Summary } from "@/contracts";
import MoneyScreen from "@/features/money/screen";
import { Overview } from "@/features/money/overview";
import { DocList } from "@/features/money/lists";
import { contribution, less, overdue } from "@/features/money/totals";
import { prefs } from "@/kit/prefs";

const { read, may, status } = vi.hoisted(() => ({
  read: vi.fn(),
  may: vi.fn(),
  status: { state: "online" },
}));
vi.mock("@/engine", () => ({ useOp: read, useHas: () => true, useStatus: () => status }));
vi.mock("@/shell/role", () => ({ useMay: may, useCan: () => may, useRole: () => "owner" }));
vi.mock("@/shell/page-bar", () => ({ PageBar: () => null }));
vi.mock("@/shell/router", () => ({ usePlace: () => ({ path: "/money", query: session.query }) }));
const session = { query: new URLSearchParams() };
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/features/customers/add-customer", () => ({ AddCustomer: () => <button>Add a customer</button> }));

const figure = (minor: number, ids: string[], currency = "INR"): Figure => ({ minor, ids, currency });
const summary: Summary = {
  from: "2026-12-01",
  to: "2026-12-29",
  received: { INR: figure(750000, ["upi"]) },
  outstanding: { INR: figure(800000, ["meera", "asha"]) },
  billed: { INR: figure(1550000, ["meera", "asha"]) },
  expenses: { INR: figure(10099, ["supplies"]) },
  refunded: {},
  credited: {},
  earned: {},
  profit: {},
  tds: {},
};
const due: Receivables = {
  as_of: summary.to,
  total: summary.outstanding,
  invoices: [
    {
      invoice: "meera",
      customer: "m",
      number: "INV/1",
      days_late: 1,
      due_date: "2026-12-28",
      minor: 450000,
      currency: "INR",
    },
    { invoice: "asha", customer: "a", number: "INV/2", days_late: 0, minor: 350000, currency: "INR" },
  ],
  buckets: {
    INR: [
      { name: "not_due", minor: 350000, ids: ["asha"], per_mille: 438 },
      { name: "1_30", minor: 450000, ids: ["meera"], per_mille: 562 },
    ],
  },
};
const unmatched = { id: "credit", amount_minor: 350000, currency: "INR", state: "unmatched" };
const render = () => renderToStaticMarkup(<Overview invoices={vi.fn()} bank={vi.fn()} write={vi.fn()} />);
function fixture(s: Summary, r: Receivables, credits: unknown[] = [], error?: Error, drafts: string[] = []) {
  read.mockImplementation((op: string, input: { type?: string }) => {
    switch (op) {
      case "money.summary":
        return { data: s, error };
      case "money.receivables":
        return { data: r };
      case "money.goal":
        return { data: { currency: "INR" } };
      case "money.bank_lines":
        return { data: credits };
      case "objects.query":
        if (input.type === "invoice")
          return { data: { total: drafts.length, rows: drafts.map((id) => ({ id })) } };
        return {
          data: {
            rows: [
              { id: "m", title: "Meera" },
              { id: "a", title: "Asha" },
            ],
          },
        };
      default:
        throw new Error(op);
    }
  });
}
beforeEach(() => {
  status.state = "online";
  may.mockReturnValue(true);
  fixture(summary, due, [unmatched]);
});
afterEach(() => prefs.set((p) => ({ ...p, language: "en" })));

it("keeps an unmatched credit separate from a partial receipt and every open invoice", () => {
  const html = render();
  expect(html).toContain("Cash received: ₹7,500.");
  expect(html).toContain("Still owed: ₹8,000.");
  expect(html).toContain("Overdue: ₹4,500.");
  expect(html).toContain("Spent: ₹100.99.");
  expect(html).toContain("Net billed before tax: ₹15,500.");
  expect(html).toMatch(/Meera.*INV\/1.*1 day late.*₹4,500.*Asha.*INV\/2.*₹3,500/);
  expect(html).toContain("Unmatched bank credit of ₹3,500. Invoice balances are unchanged.");
  expect(html).not.toContain("₹11,000");
  expect(overdue(due)).toEqual({ INR: figure(450000, ["meera"]) });
  expect(read).toHaveBeenCalledWith("money.summary", {}, expect.anything());
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(render()).toContain("मिली रकम: ₹7,500.");
  expect(render()).toContain("बिलों की बकाया रकम नहीं बदली है।");
});

it("uses the right source field and sign for balances, pre-tax bills, refunds and tax", () => {
  const row = (type: string, fields: Obj["fields"]) => ({ type, fields }) as Obj;
  const invoice = row("invoice", {
    total: figure(1200000, []),
    taxable: figure(1000000, []),
    balance: figure(450000, []),
  });
  expect(contribution(invoice, "balance")?.minor).toBe(450000);
  expect(contribution(invoice, "billed")?.minor).toBe(1000000);
  expect(contribution(row("payment", { amount: figure(90, []), tds: figure(10, []) }), "tds")?.minor).toBe(
    10,
  );
  expect(contribution(row("credit_note", { taxable: figure(900, []) }), "billed")?.minor).toBe(-900);
  expect(contribution(row("refund", { amount: figure(125, []) }), "cash")?.minor).toBe(-125);
  expect(contribution(row("expense", { amount: figure(50, []) }), "profit")?.minor).toBe(-50);
});

it("keeps refunds and credits in their own currencies, including a net zero and a refund-only currency", () => {
  const refunded = { INR: figure(750000, ["back"]), USD: figure(1234, ["usd-back"], "USD") };
  expect(less(summary.received, refunded)).toEqual({
    INR: figure(0, ["upi", "back"]),
    USD: figure(-1234, ["usd-back"], "USD"),
  });
  fixture({ ...summary, refunded, credited: { INR: figure(1900, ["note"]) } }, due);
  const html = render();
  expect(html).toContain("Cash received: ₹0.");
  expect(html).toMatch(/Cash received: -.*12\.34/);
  expect(html).toContain("Net billed before tax: ₹15,481.");
  expect(html).toContain("This month, after refunds");
});

it("shows one useful starting point without empty goal amounts or invented totals", () => {
  fixture(
    { ...summary, received: {}, outstanding: {}, expenses: {}, billed: {} },
    { ...due, invoices: [], buckets: {}, total: {} },
  );
  const html = render();
  expect(html).toContain("Write an invoice");
  expect(html).not.toContain("₹");
  expect(html).not.toContain("Cash received");
  may.mockReturnValue(false);
  expect(render()).not.toContain("Write an invoice");
  expect(render()).not.toContain("Set a goal");
});

it("does not surface bank details without access or present cached balances after a read fails", () => {
  may.mockReturnValue(false);
  expect(render()).not.toContain("Review statement");
  expect(read).toHaveBeenCalledWith(
    "money.bank_lines",
    { state: "unmatched" },
    expect.objectContaining({ enabled: false }),
  );
  fixture(summary, due, [], new Error("Access denied"));
  expect(render()).toContain("Access denied");
  expect(render()).not.toContain("₹");
  status.state = "connecting";
  expect(renderToStaticMarkup(<MoneyScreen />)).toContain("Current balances could not be verified.");
});

it("counts only cleared receipts and omits subtotals when the result is truncated", () => {
  const rows = ["cleared", "pending", "reversed", "bounced"].map((state, index) => ({
    state,
    id: state,
    title: state,
    type: "payment",
    fields: { amount: figure((index + 1) * 100, []) },
  }));
  const list = (total: number) => {
    read.mockReturnValue({ data: { rows, total } });
    return renderToStaticMarkup(<DocList kind="payment" />);
  };
  expect(list(4).split("<tfoot")[1]).toMatch(/Cleared payments.*₹1</);
  expect(list(600)).not.toContain("<tfoot");
  expect(list(600)).toContain("Next");
});

it("keeps historical views reachable and gives a specialist tab precedence over an old list selection", () => {
  const screen = (url: string) => {
    session.query = new URLSearchParams(url);
    read.mockImplementation((op: string, input: { type: string }) => {
      if (op !== "objects.query") throw new Error(op);
      return { data: { total: 0, rows: [] }, type: input.type };
    });
    return renderToStaticMarkup(<MoneyScreen />);
  };
  const html = screen("view=payment");
  expect(html.match(/role="radio"/g)).toHaveLength(4);
  expect(html).toContain("More views");
  expect(html).toContain("No payments recorded yet");
  expect(screen("view=expense")).toContain("No expenses recorded yet");
  expect(screen("view=invoice")).toContain("No invoices yet");
  expect(screen("tab=offers&view=expense&panel=doc:test")).toContain("No offers yet");
  expect(screen("tab=orders")).toContain("No orders yet");
});

it("refuses a historical bank link before reading a restricted statement", () => {
  may.mockImplementation((op: string) => op !== "money.bank_lines");
  session.query = new URLSearchParams("tab=bank");
  read.mockClear();
  expect(renderToStaticMarkup(<MoneyScreen />)).toContain("You do not have access to this view.");
  expect(read).not.toHaveBeenCalled();
});

it("resumes a draft without counting its invoice value as billed", () => {
  fixture(
    { ...summary, received: {}, billed: {}, expenses: {}, outstanding: {} },
    { ...due, invoices: [], total: {}, buckets: {} },
    [],
    undefined,
    ["draft"],
  );
  const html = render();
  expect(html).toContain("Open draft invoice");
  expect(html).not.toContain("Net billed");
  expect(html).not.toContain("₹");
});
