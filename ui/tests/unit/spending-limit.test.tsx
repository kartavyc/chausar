import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import type { Allowance, GenerationSpend, Output } from "@/contracts";
import { SpendingLimitSection } from "@/features/permissions/spending-limit";
import {
  formatSpendingAmount,
  parseSpendingAmount,
  spendingAmountText,
} from "@/features/permissions/spending-limit-money";
import { prefs } from "@/kit/prefs";

type View = Output<"permissions.spending_limit">;
const fixture = vi.hoisted(() => ({
  online: true,
  supported: true,
  media: true,
  services: true,
  report: {} as GenerationSpend,
  balances: [] as Allowance[],
  fail: "",
  hostOwner: true as boolean | undefined,
  data: {} as View,
  read: vi.fn(),
}));

vi.mock("@/shell/role", () => ({
  useCan: () => (op: string) =>
    (fixture.media || op !== "content.paid_limit") && (fixture.services || op !== "connections.allowance"),
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({
    id: "fictional-workshop",
    name: "Paper studio",
    currency: "INR",
    timezone: "Asia/Kolkata",
  }),
  useStatus: () => ({ state: fixture.online ? "online" : "connecting" }),
  useHasAll: () => fixture.supported,
  useOp: (op: string, input: unknown, options: unknown) => {
    fixture.read(op, input, options);
    const error = op === fixture.fail ? { message: "Read failed" } : undefined;
    if (op === "content.spend") return { data: fixture.report, error };
    if (op === "connectors.list")
      return {
        data: {
          connectors: [
            {
              name: "Studio search",
              priced: true,
              connections: fixture.balances.map((_, index) => ({
                id: String(index),
                state: "ready",
                label: "Desk " + index,
              })),
            },
            { name: "Free service", priced: false, connections: [{ id: "free", state: "ready" }] },
            { name: "Removed", priced: true, connections: [{ id: "gone", state: "removed" }] },
          ],
        },
        error,
      };
    if (op === "connections.allowance")
      return { data: fixture.balances[Number((input as { id: string }).id)], error };
    return { data: op === "people.me" ? { role: "owner", host_owner: fixture.hostOwner } : fixture.data };
  },
}));

const view = () => renderToStaticMarkup(<SpendingLimitSection />);

beforeEach(() => {
  fixture.online = true;
  fixture.supported = true;
  fixture.media = true;
  fixture.services = true;
  fixture.fail = "";
  fixture.balances = [];
  fixture.report = {
    actual: [],
    estimates: [],
    pending_estimates: [],
    pending_unpriced: 0,
    outstanding: 0,
    unpriced: 0,
    limit: 4,
    open_limit: 9,
    open_units: 7,
    always_ask: true,
    ask_kinds: [],
    revision: "reviewed",
  };
  fixture.hostOwner = true;
  fixture.data = {
    workspace_id: "fictional-workshop",
    revision: "fictional-revision",
    limit: { amount: { minor: 10_001, currency: "KWD" }, period: "week", timezone: "Asia/Kuwait" },
    spent: { minor: 1_125, currency: "KWD" },
    reserved: { minor: 2_002, currency: "KWD" },
    remaining: { minor: 6_874, currency: "KWD" },
  };
  fixture.read.mockClear();
  const originalPrefs = prefs.get();
  prefs.set({ ...originalPrefs, language: "en" });
  return () => prefs.set(originalPrefs);
});

it.each([{ hostOwner: false }, { hostOwner: undefined }, { online: false }, { supported: false }])(
  "requires confirmed host ownership, an online engine and both operations (%o)",
  (access) => {
    Object.assign(fixture, access);
    expect(view()).toBe("");
    expect(fixture.read.mock.calls.map(([op]) => op)).toEqual(["people.me"]);
  },
);

it("shows the saved zone and exact backend totals with separate labels and listens for changes", () => {
  const html = view();
  expect(fixture.read).toHaveBeenCalledWith(
    "permissions.spending_limit",
    {},
    {
      topics: ["settings", "receipts"],
      every: 60_000,
    },
  );
  expect(html).toContain("Every week · Asia/Kuwait");
  expect(html).toMatch(/>Spent<[^>]+><[^>]+>KWD\s1\.125/);
  expect(html).toMatch(/>Pending<[^>]+><[^>]+>KWD\s2\.002/);
  expect(html).toMatch(/>Available<[^>]+><[^>]+>KWD\s6\.874/);
});

it("distinguishes paid media and only offers the route to an eligible owner", () => {
  expect(view()).toContain('href="/content?view=generations"');
  fixture.media = false;
  const html = view();
  expect(html).toContain("Paid pictures and videos have separate limits.");
  expect(html).not.toContain("/content?view=generations");
});

it("shows a genuine zero separately from an unavailable amount in Hindi", () => {
  fixture.data = { ...fixture.data, spent: null, reserved: { minor: 0, currency: "KWD" } };
  prefs.set((p) => ({ ...p, language: "hi" }));
  const html = view();
  expect(html).toContain("खर्च की सीमा");
  expect(html).toContain("मीडिया की सीमाएँ देखें");
  expect(html).toContain("हर हफ़्ते · Asia/Kuwait");
  expect(html).toMatch(/>खर्च हुआ<[^>]+><[^>]+>उपलब्ध नहीं/);
  expect(html).toMatch(/>लंबित<[^>]+><[^>]+>KWD\s0\.000/);
});

it("withholds controls for an answer from a different workspace", () => {
  fixture.data = { ...fixture.data, workspace_id: "other-workshop" };
  const html = view();
  expect(html).toContain("Could not verify the spending limit for this workspace.");
  expect(html).not.toContain("Edit spending limit");
  expect(html).not.toContain("Clear spending limit");
  expect(html).not.toContain("KWD");
});

it("separates account headroom, workspace capacity and the maximum per new run", () => {
  fixture.data.remaining = { minor: 0, currency: "KWD" };
  const html = view();
  expect(html).toContain("No room for new payments");
  expect(html).toContain("Approval cannot override the limit");
  expect(html).toContain("Paid media · Paper studio");
  expect(html).toContain("7 open · limit 9 · room for 2 more");
  expect(html).toContain("limit of 4 paid pictures");
  expect(html).toContain("owner must approve each paid media request");
  expect(fixture.read).toHaveBeenCalledWith(
    "content.spend",
    {},
    { topics: ["content", "content_generations", "policies"] },
  );
  fixture.report = { ...fixture.report, always_ask: false, limit: 0, open_limit: 1 };
  const lowered = view();
  expect(lowered).toContain("7 open · limit 1 · no room for new orders");
  expect(lowered).toContain("Agents and workflows cannot order");
  expect(lowered).toContain("usual approval rules");
});

it("keeps each media record, estimate and missing price separate even without an account cap", () => {
  fixture.data = { workspace_id: fixture.data.workspace_id, revision: "a", limit: null };
  fixture.report = {
    ...fixture.report,
    open_limit: null,
    actual: [
      { minor: 100, currency: "USD" },
      { minor: 25, currency: "JPY" },
    ],
    estimates: [{ minor: 75, currency: "USD" }],
    pending_estimates: [{ minor: 123, currency: "KWD" }],
    pending_unpriced: 2,
    unpriced: 1,
    outstanding: 3,
  };
  const html = view().replaceAll(/\s/g, " ");
  expect(html).toContain("No spending limit set");
  expect(html).toContain("7, no limit set");
  expect(html).toMatch(/Provider and owner records.*USD 1.00.*JPY 25.*Estimates for finished work.*USD 0.75/);
  expect(html).toContain("Pending estimate · KWD 0.123");
  expect(html).toContain("Pending without an estimate · 2");
  expect(html).toContain("Finished without an estimate · 1");
  expect(html).not.toContain("USD 1.75");
  expect(html).toContain("<summary");
});

it("does not infer a default approval or a free slot from an older report", () => {
  for (const key of ["open_units", "open_limit", "always_ask", "revision"])
    Reflect.deleteProperty(fixture.report, key);
  const html = view();
  expect(html).toContain("approval settings are unavailable");
  expect(html).toContain("count unavailable");
  expect(html).not.toContain("usual approval rules");
});

it("reads only paid accounts and keeps rolling allowances separate from the account currency", () => {
  fixture.balances = [
    {
      connection_id: "0",
      priced: true,
      monthly: { minor: 500, currency: "USD" },
      used: { minor: 211, currency: "USD" },
      left: { minor: 289, currency: "USD" },
    },
    {
      connection_id: "1",
      priced: true,
      monthly: { minor: 500, currency: "KWD" },
      used: { minor: 500, currency: "KWD" },
      left: { minor: 0, currency: "KWD" },
    },
    { connection_id: "2", priced: true, monthly: null },
  ];
  const html = view().replaceAll(/\s/g, " ");
  expect(html).toContain("Paid service allowances · Paper studio");
  expect(html).toContain("USD 2.89 left of USD 5.00");
  expect(html).toContain("USD 2.11 used in the last 30 days");
  expect(html).toContain("account limit blocks payments outside KWD");
  expect(html).toContain("KWD 0.000 left of KWD 0.500");
  expect(html).toContain("No 30-day allowance set");
  expect(
    fixture.read.mock.calls.filter(([op]) => op === "connections.allowance").map(([, input]) => input),
  ).toEqual([{ id: "0" }, { id: "1" }, { id: "2" }]);
  expect(fixture.read.mock.calls.map(([op]) => op)).not.toContain("connections.allowance_set");
  prefs.set((p) => ({ ...p, language: "hi" }));
  const hi = view().replaceAll(/\s/g, " ");
  expect(hi).toContain("USD 5.00 में से USD 2.89 बाकी");
  expect(hi).toContain("2 और की जगह");
  expect(hi).toContain("हर बार मालिक की मंज़ूरी चाहिए");
});

it("withholds mismatched balances and stale answers without hiding unaffected limits", () => {
  fixture.balances = [
    {
      connection_id: "wrong",
      priced: true,
      monthly: { minor: 90, currency: "USD" },
      left: { minor: 45, currency: "USD" },
    },
    {
      connection_id: "1",
      priced: true,
      monthly: { minor: 100, currency: "USD" },
      left: { minor: 7, currency: "JPY" },
    },
  ];
  expect(view()).toContain("Could not verify this service allowance");
  expect(view()).toContain("Remaining allowance unavailable");
  expect(view()).not.toMatch(/USD|JPY/);
  fixture.fail = "content.spend";
  expect(view()).toContain("Read failed");
  expect(view()).not.toContain("room for 2 more");
  fixture.fail = "connections.allowance";
  expect(view()).not.toContain("Remaining allowance unavailable");
  expect(view()).toContain("room for 2 more");
});

it("skips optional reads entirely when the owner cannot access them", () => {
  fixture.services = false;
  fixture.media = false;
  expect(view()).toContain("Edit spending limit");
  expect(fixture.read.mock.calls.map(([op]) => op)).toEqual(["people.me", "permissions.spending_limit"]);
});

it.each([
  ["JPY", "1250", 1250],
  ["KWD", "12.345", 12345],
  ["USD", "12.34", 1234],
  ["INR", "0.01", 1],
  ["KWD", "9007199254740.991", Number.MAX_SAFE_INTEGER],
  ["USD", "90071992547409.91", Number.MAX_SAFE_INTEGER],
])("round trips %s exactly as %s", (currency, text, minor) => {
  const amount = { minor, currency };
  expect(parseSpendingAmount(text, currency)).toEqual(amount);
  expect(spendingAmountText(amount)).toBe(text);
  expect(formatSpendingAmount(amount).replaceAll(/[,\s]/g, "")).toBe(currency + text);
});

it.each([
  ["JPY", "1.2"],
  ["KWD", "1.0001"],
  ["KWD", "9007199254740.992"],
  ["INR", "0.00"],
  ["USD", "-12"],
  ["USD", "1e3"],
  ["USD", "12,50"],
  ["USD", ""],
])("rejects %s amount %s without rounding or guessing", (currency, text) => {
  expect(parseSpendingAmount(text, currency)).toBeNull();
});

it("shows the saved categories in spending and keeps the broader rule in force", () => {
  fixture.report = { ...fixture.report, always_ask: false, ask_kinds: ["video", "3d"] };
  expect(view()).toContain("Edit media approvals and limits");
  expect(view()).toContain("paid orders · Videos, 3D models");
  prefs.set((old) => ({ ...old, language: "hi" }));
  expect(view()).toContain("वीडियो, 3D मॉडल");
  fixture.report.always_ask = true;
  expect(view()).toContain("हर बार मालिक की मंज़ूरी चाहिए");
  expect(view()).not.toContain("वीडियो, 3D मॉडल");
});
