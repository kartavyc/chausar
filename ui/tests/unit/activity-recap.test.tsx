import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Output } from "@/engine";
import { recapDay, validRecapEnd } from "@/features/activity/recap";
import ActivityScreen from "@/features/activity/screen";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  allowed: true,
  supported: true,
  read: vi.fn(),
  retry: vi.fn(),
  data: undefined as Output<"conversations.recap"> | undefined,
  error: false,
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "fixture", timezone: "America/New_York" }),
  useOperations: () => ({
    data: new Map(fixture.supported ? [["conversations.recap", {}]] : []),
  }),
  useOp: (op: string, input: unknown, options: unknown) => {
    fixture.read(op, input, options);
    return { data: fixture.data, error: fixture.error, isFetching: false, refetch: fixture.retry };
  },
}));
vi.mock("@/shell/role", () => ({
  useCan: () => () => fixture.allowed,
  useRole: () => "viewer",
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  useQueryValue: () => ["recap", vi.fn()],
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Page: ({ children }: Pick<ComponentProps<typeof import("@/kit").Page>, "children">) => (
    <main>{children}</main>
  ),
  useNow: () => Date.parse("2024-03-12T03:59:00Z"),
}));

const recap: Output<"conversations.recap"> = {
  start: "2024-03-09",
  through: "2024-03-11",
  timezone: "America/New_York",
  today: "2024-03-11",
  messages: 3,
  active_days: 2,
  active_agents: 1,
  daily: [2, 0, 1],
  runs: 4,
  done: 1,
  failed: 1,
  stopped: 1,
  open: 1,
  replies: 2,
  agents: [
    {
      agent_id: "sample",
      name: "Sample reader",
      runs: 4,
      done: 1,
      failed: 1,
      stopped: 1,
      open: 1,
      replies: 2,
    },
  ],
};

const originalPrefs = prefs.get();
beforeEach(() => {
  fixture.allowed = true;
  fixture.supported = true;
  fixture.data = recap;
  fixture.error = false;
  fixture.read.mockClear();
  prefs.set({ ...originalPrefs, language: "en" });
  return () => prefs.set(originalPrefs);
});

const view = () => renderToStaticMarkup(<ActivityScreen />);

describe("Personal activity recap", () => {
  it("uses calendar days across DST, and rejects dates outside the selected period's bounds", () => {
    expect(recapDay("2024-03-09", 2)).toBe("2024-03-11");
    expect(recapDay("2024-02-28", 1)).toBe("2024-02-29");
    expect(recapDay("1970-01-01", 365)).toBe("1971-01-01");
    expect(validRecapEnd("", "1971-01-01", "2024-03-11")).toBe(true);
    expect(validRecapEnd("1971-01-01", "1971-01-01", "2024-03-11")).toBe(true);
    expect(validRecapEnd("2024-03-11", "1971-01-01", "2024-03-11")).toBe(true);
    for (const invalid of ["1970-12-31", "2024-03-12", "2024-02-30", "2024-2-28"]) {
      expect(validRecapEnd(invalid, "1971-01-01", "2024-03-11")).toBe(false);
    }
  });

  it("reads the latest 30 days, and renders totals, per-agent outcomes and zero-count days", () => {
    const html = view();
    expect(fixture.read).toHaveBeenCalledWith(
      "conversations.recap",
      { days: 30 },
      { topics: expect.arrayContaining(["messages", "runs", "workspaces", "devices"]) },
    );
    expect(html).toContain("America/New_York");
    expect(html).toContain('max="2024-03-11"');
    expect(html).toContain("Messages you sent");
    expect(html).toContain("Sample reader");
    expect(html).toContain("Runs stopped");
    expect(html).toContain("Open runs");
    expect(html).toContain("<table");
    expect(html).toMatch(/<time dateTime="2024-03-10">[^<]+<\/time><\/th><td[^>]*>0<\/td>/i);
  });

  it("localizes the report and replaces stale totals on errors", () => {
    prefs.set({ ...originalPrefs, language: "hi" });
    expect(view()).toContain("हर दिन की गिनती दिखाएँ");
    expect(view()).toContain("आपके भेजे संदेश");
    fixture.error = true;
    const html = view();
    expect(html).toContain('role="alert"');
    expect(html).toContain("आपकी गतिविधि का सार लोड नहीं हो सका।");
    expect(html).toContain("फिर से कोशिश करें");
    expect(html).not.toContain("Sample reader");
  });

  it("shows loading and empty states and skips reads without capability or permission", () => {
    fixture.data = undefined;
    expect(view()).toContain('aria-label="Loading"');
    fixture.data = {
      ...recap,
      messages: 0,
      replies: 0,
      active_days: 0,
      active_agents: 0,
      runs: 0,
      done: 0,
      failed: 0,
      stopped: 0,
      open: 0,
      daily: [0, 0, 0],
      agents: [],
    };
    expect(view()).toContain("No personal activity in this period.");
    fixture.read.mockClear();
    fixture.allowed = false;
    expect(view()).not.toContain("Your totals");
    fixture.allowed = true;
    fixture.supported = false;
    expect(view()).not.toContain("Your totals");
    expect(fixture.read).not.toHaveBeenCalled();
  });
});
