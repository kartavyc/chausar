import type { ReactNode } from "react";
import { Usage } from "@/features/settings/usage";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Provider } from "@/contracts";
import { prefs } from "@/kit/prefs";
import { resetTime } from "@/features/ai/plan-window";
import { AccountLimits, SidebarLimits } from "@/shell/sidebar-limits";
import { TipProvider } from "@/kit/overlay";

const now = Date.UTC(2026, 11, 29, 5);
const short = { name: "5 hours", window_minutes: 300, used_percent: 66, resets_at: now + 600_000 };
const week = { name: "Weekly", window_minutes: 10_080, used_percent: 12.5, resets_at: now + 86_400_000 };
const account: Provider = {
  id: "office",
  name: "Studio AI",
  account: "Ira",
  state: "ready",
  kind: "program",
  checked_at: now - 60_000,
  connected: true,
  custom: false,
  default: true,
  models: [],
  limits: [short, week],
};
const query = vi.hoisted(() => vi.fn());
vi.mock("@/engine", () => ({
  useOp: query,
  useCurrentServer: () => ({ id: "desk" }),
  useWorkspace: () => ({ id: "studio", name: "Paper Studio", timezone: "Asia/Kolkata" }),
  useHas: () => true,
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  useQueryValue: () => ["office", vi.fn()],
}));
vi.mock("@/features/agents/use-agents", () => ({ useAgents: () => ({ byId: new Map() }) }));
vi.mock("@/features/settings/target", () => ({
  SettingTarget: ({ children }: { children: ReactNode }) => children,
}));
vi.mock("@/kit/time", () => ({ useNow: () => now }));
afterEach(() => {
  query.mockReset();
  prefs.set((p) => ({ ...p, language: "en" }));
});
function render(list: Provider[], error?: object) {
  query.mockReturnValue({ data: list, error });
  return renderToStaticMarkup(<AccountLimits onOpenUsage={vi.fn()} />);
}

it("reads on demand without starting detection or a polling interval", () => {
  const closed = renderToStaticMarkup(
    <TipProvider>
      <SidebarLimits />
    </TipProvider>,
  );
  expect(closed).toContain('aria-expanded="false"');
  expect(query).not.toHaveBeenCalled();
  const html = render([account]);
  expect(query.mock.calls).toEqual([["providers.list", {}]]);
  expect(html).toContain("Account checked 1 min ago");
  expect(html).toContain("34% left");
  expect(html).toContain("87.5% left");
  for (const limit of [short, week]) {
    expect(html).toContain('aria-label="' + limit.name + ' remaining"');
    expect(html).toContain("Starts again " + resetTime(limit.resets_at, "Asia/Kolkata"));
  }
});

it("shows each allowed sign-in and its exact usage link, even for identical names", () => {
  const html = render([
    account,
    { ...account, id: "second & desk", limits: [] },
    { ...account, id: "disconnected", connected: false },
    { ...account, id: "private", works_here: false },
    { ...account, id: "expired", state: "needs_sign_in" },
  ]);
  expect(html).toContain("Studio AI · Ira · office");
  expect(html).toContain("Studio AI · Ira · second &amp; desk");
  expect(html).toContain('href="/settings/usage?provider=office"');
  expect(html).toContain('href="/settings/usage?provider=second+%26+desk"');
  expect(html).not.toMatch(/private|expired|disconnected/);
  expect(html).toContain("Usage not reported");
  expect(html.match(/role="meter"/g)).toHaveLength(2);
  expect(render([account], { message: "Access denied" })).not.toMatch(/Ira|office|left/);
  expect(render([])).toContain("No AI accounts are connected");
});

it("keeps an exhausted limit distinct from invalid, missing and elapsed values", () => {
  const full = render([{ ...account, limits: [{ ...short, used_percent: 100, resets_at: null }] }]);
  expect(full).toContain("0% left");
  expect(full).toContain("Reset time not reported");
  expect(full).not.toContain("Starts again");
  expect(render([{ ...account, limits: [{ ...short, used_percent: 99.999 }] }])).toContain(
    "Less than 0.01% left",
  );
  const expired = render([{ ...account, limits: [{ ...week, resets_at: now }] }]);
  expect(expired).toContain("Weekly reset time has passed");
  expect(expired).not.toMatch(/% left|meter|Starts again/);
  for (const used_percent of [-1, 101, NaN, Infinity]) {
    const html = render([
      { ...account, limits: [{ ...short, used_percent, resets_at: Number.MAX_SAFE_INTEGER }] },
    ]);
    expect(html).toContain("Usage not reported");
    expect(html).not.toMatch(/% left|meter|Starts again/);
  }
});

it("withholds stale, future or undated readings even before the planned reset", () => {
  for (const checked_at of [now - 3_600_000, now + 1, null]) {
    const html = render([{ ...account, checked_at }]);
    expect(html).toContain("Out of date");
    expect(html).not.toMatch(/% left|meter/);
  }
});

it("translates the window and remaining amount in Hindi while preserving named limits", () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  const html = render([{ ...account, limits: [short, { ...week, name: "Studio Plus, weekly" }] }]);
  expect(html).toContain("5 घंटे");
  expect(html).toContain("Studio Plus, हफ़्ते भर");
  expect(html).toContain("34% बाकी");
  expect(html).toContain("87.5% बाकी");
  expect(html).toContain(resetTime(week.resets_at, "Asia/Kolkata"));
});

it("scopes every usage read to the linked sign-in in the open workspace", () => {
  query.mockImplementation((op: string) => ({
    data: op === "providers.list" ? [{ ...account, id: "other", account: "Meera" }, account] : [],
  }));
  const html = renderToStaticMarkup(<Usage />);
  expect(html).toContain("Remove filter for Studio AI · Ira");
  expect(html).not.toContain("Meera");
  const reads = query.mock.calls.filter(([op]) => op === "usage.summary");
  expect(reads).toHaveLength(4);
  for (const [, input] of reads)
    expect(input).toMatchObject({ provider_id: "office", workspace_id: "studio" });
});

it("does not silently show all accounts if access to a linked account is withdrawn", () => {
  query.mockReturnValue({ data: [{ ...account, works_here: false }] });
  const html = renderToStaticMarkup(<Usage />);
  expect(html).toContain("This AI account is unavailable in this workspace.");
  expect(html).not.toContain("Ira");
  expect(query.mock.calls.map(([op]) => op)).toEqual(["providers.list"]);
});
