import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import type { Output } from "@/contracts";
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
  hostOwner: true as boolean | undefined,
  data: {} as View,
  read: vi.fn(),
}));

vi.mock("@/shell/role", () => ({
  useCan: () => (op: string) => fixture.media || op !== "content.paid_limit",
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "fictional-workshop", currency: "INR", timezone: "Asia/Kolkata" }),
  useStatus: () => ({ state: fixture.online ? "online" : "connecting" }),
  useHasAll: () => fixture.supported,
  useOp: (op: string, input: unknown, options: unknown) => {
    fixture.read(op, input, options);
    return { data: op === "people.me" ? { role: "owner", host_owner: fixture.hostOwner } : fixture.data };
  },
}));

const view = () => renderToStaticMarkup(<SpendingLimitSection />);

beforeEach(() => {
  fixture.online = true;
  fixture.supported = true;
  fixture.media = true;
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
