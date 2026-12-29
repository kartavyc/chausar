import type { ReactNode } from "react";
import { Usage } from "@/features/settings/usage";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Limit, Provider } from "@/contracts";
import { usageAccounts } from "@/features/settings/usage-accounts";
import { UsagePlans } from "@/features/settings/usage-plans";
import { prefs } from "@/kit/prefs";

const now = Date.UTC(2026, 11, 31, 23, 0);
vi.mock("@/kit/time", () => ({ useNow: () => now }));

const query = vi.hoisted(() => vi.fn());
vi.mock("@/engine", () => ({
  useOp: query,
  useCurrentServer: () => ({ id: "desk" }),
  useWorkspace: () => ({ ...ws, id: "studio" }),
  useHas: () => true,
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  useQueryValue: () => ["design", vi.fn()],
}));
vi.mock("@/features/agents/use-agents", () => ({ useAgents: () => ({ byId: new Map() }) }));
vi.mock("@/features/settings/target", () => ({
  SettingTarget: ({ children }: { children: ReactNode }) => children,
}));

const ws = { name: "Studio", timezone: "Asia/Kolkata" };
const weekly = { name: "Weekly", window_minutes: 10080, used_percent: 40, resets_at: now + 3_600_000 };
const account: Provider = {
  id: "design",
  name: "Studio AI",
  account: "Ira",
  state: "ready",
  kind: "api",
  checked_at: now - 30_000,
  connected: true,
  custom: true,
  default: false,
  models: [],
  limits: [weekly],
};

const render = (providers: Provider[], selected?: string) =>
  renderToStaticMarkup(
    <UsagePlans ws={ws} accounts={usageAccounts(providers)} selected={selected} onSelect={vi.fn()} />,
  );
const windows = (...limits: Limit[]) => render([{ ...account, limits }]);

afterEach(() => prefs.set((p) => ({ ...p, language: "en" })));

it("keeps each reported window and shows the workspace date across the new year", () => {
  const html = windows(
    weekly,
    { ...weekly, name: "Design, weekly", used_percent: 97.25 },
    { name: "5 hours", window_minutes: 300, used_percent: 100 },
  );
  expect(html).toContain("Starts again 1 Jan 2027");
  expect(html).toContain("Account checked 1 Jan 2027");
  expect(html).toContain('aria-label="Weekly remaining"');
  expect(html).toContain('aria-label="Design, weekly remaining"');
  expect(html).toContain('aria-valuenow="2.75"');
  expect(html).toContain("0% left");
  expect(html).toContain("Reset time not reported");
  expect(html.match(/role="meter"/g)).toHaveLength(3);
  expect(windows({ ...weekly, used_percent: 99.999 })).toContain("Less than 0.01% left");
  expect(windows({ ...weekly, used_percent: 0.001 })).toContain("Over 99.99% left");
  expect(windows({ ...weekly, name: "", resets_at: null })).toContain("Weekly remaining");
});

it("withholds expired, invalid and stale balances even if a future reset is known", () => {
  for (const checked_at of [now - 3_600_000, now + 1, undefined, null]) {
    const html = render([{ ...account, checked_at }]);
    expect(html).toContain("Out of date");
    expect(html).not.toMatch(/meter|% left/);
  }
  for (const used_percent of [NaN, Infinity, -1, 100.001]) {
    const html = windows({ ...weekly, used_percent, resets_at: Number.MAX_SAFE_INTEGER });
    expect(html).toContain("Usage not reported");
    expect(html).toContain("Reset time not reported");
    expect(html).not.toMatch(/meter|% left|Starts again/);
  }
  const past = windows({ ...weekly, resets_at: now });
  expect(past).toContain("Weekly reset time has passed");
  expect(past).not.toMatch(/meter|% left|Starts again/);
});

it("filters before disambiguating sign-ins and never substitutes a different account", () => {
  const rows = [
    account,
    { ...account, id: "sales", limits: [] },
    { ...account, id: "private", works_here: false },
    { ...account, id: "old", connected: false },
  ];
  const html = render(rows);
  expect(html).toContain("View usage for Studio AI · Ira · design");
  expect(html).toContain("View usage for Studio AI · Ira · sales");
  expect(html).not.toMatch(/· private|· old|Refresh limits/);
  expect(render(rows, "sales")).toContain("Usage not reported");
  expect(render(rows, "sales")).not.toContain("60% left");
  expect(render(rows, "private")).toContain("No plan details");
  expect(render(rows, "private")).not.toMatch(/Ira|Studio AI|Weekly/);
  expect(render([])).toContain("No AI accounts are connected");
});

it("reads named plans, partial usage and missing resets in Hindi", () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  const html = windows({ ...weekly, name: "Studio Plus, weekly", resets_at: null });
  expect(html).toContain("प्लान की सीमाएँ");
  expect(html).toContain("Studio Plus, हफ़्ते भर");
  expect(html).toContain("60% बाकी");
  expect(html).toContain("फिर शुरू होने का समय नहीं मिला");
  expect(html).not.toMatch(/Last reported limits|Starts again|remaining/);
});

it("withholds stale costs and exports on a failed refresh, preserving the selected account limits", () => {
  query.mockImplementation((op: string) =>
    op === "providers.list"
      ? { data: [account] }
      : { data: [{ key: "old", cost_micros: 1500000 }], error: { message: "Usage unavailable" } },
  );
  const html = renderToStaticMarkup(<Usage />);
  expect(html).toContain("Usage unavailable");
  expect(html).toContain("Try again");
  expect(html).toContain("Studio AI · Ira");
  expect(html).toContain("60% left");
  expect(html).not.toMatch(/1\.50|Download CSV|No recorded AI use/);
});
