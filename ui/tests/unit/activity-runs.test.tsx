import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import ActivityScreen from "@/features/activity/screen";
import { emptyFilters, historyInput, runPageSize } from "@/features/activity/run-filters";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  workspace: "workshop",
  view: "runs",
  allowed: new Set<string>(),
  operations: new Map<string, { input_schema?: unknown }>(),
  agents: [] as { id: string; name: string; workspace_id: string }[],
  runs: [] as {
    id: string;
    title: string;
    workspace_id: string;
    agent_id: string;
    state: string;
    updated_at: number;
  }[],
  read: vi.fn(),
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: fixture.workspace }),
  useHas: (op: string) => fixture.operations.has(op),
  useOperations: () => ({ data: fixture.operations }),
  useOp: (op: string, input: unknown) => {
    fixture.read(op, input);
    return { data: op === "runs.list" ? fixture.runs : op === "agents.list" ? fixture.agents : [] };
  },
}));
vi.mock("@/shell/role", () => ({
  useRole: () => "viewer",
  useMay: (op: string) => fixture.allowed.has(op),
  useCan: () => (op: string) => fixture.allowed.has(op),
}));
vi.mock("@/shell/panel", () => ({ canOpen: () => true, openPanel: vi.fn() }));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  useQueryValue: () => [fixture.view, vi.fn()],
  usePlace: () => ({ path: "/activity", query: new URLSearchParams({ view: fixture.view }) }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Page: ({ children, tools }: Pick<ComponentProps<typeof import("@/kit").Page>, "children" | "tools">) => (
    <main>
      {tools}
      {children}
    </main>
  ),
  Time: ({ at }: { at: number }) => <time dateTime={new Date(at).toISOString()} />,
}));

const originalPrefs = prefs.get();
const view = () => renderToStaticMarkup(<ActivityScreen />);
beforeEach(() => {
  fixture.workspace = "workshop";
  fixture.view = "runs";
  fixture.allowed = new Set(["runs.list", "runs.get", "agents.list", "activity.list", "receipts.list"]);
  fixture.operations = new Map([...fixture.allowed].map((op) => [op, {}]));
  fixture.operations.set("runs.list", {
    input_schema: { properties: { updated_from: {}, updated_before: {} } },
  });
  fixture.agents = [{ id: "agt_reviewer", name: "Supply reviewer", workspace_id: "workshop" }];
  fixture.runs = Array.from({ length: runPageSize + 1 }, (_, i) => ({
    id: `run_${i}`,
    title: `Supply review ${i + 1}`,
    workspace_id: "workshop",
    agent_id: "agt_reviewer",
    state: i === 0 ? "failed" : "waiting",
    updated_at: Date.UTC(2024, 2, 10, 12),
  }));
  fixture.read.mockClear();
  prefs.set({ ...originalPrefs, language: "en" });
  return () => prefs.set(originalPrefs);
});

describe("Activity run filtering", () => {
  it("sends status, agent and inclusive local dates in a single paged read", () => {
    const input = historyInput({
      agent: "agt_reviewer",
      state: "failed",
      from: "2024-03-10",
      to: "2024-03-10",
    });
    expect(input).toEqual({
      agent_id: "agt_reviewer",
      state: "failed",
      updated_from: new Date(2024, 2, 10).getTime(),
      updated_before: new Date(2024, 2, 11).getTime(),
      limit: runPageSize + 1,
    });
    expect(historyInput({ ...emptyFilters, from: "2024-11-03", to: "2024-11-03" })).toMatchObject({
      updated_from: new Date(2024, 10, 3).getTime(),
      updated_before: new Date(2024, 10, 4).getTime(),
    });
  });

  it("supports open bounds and rejects reversed or invalid dates", () => {
    expect(historyInput({ ...emptyFilters, to: "2024-02-29" })).toMatchObject({
      updated_from: undefined,
      updated_before: new Date(2024, 2, 1).getTime(),
    });
    expect(historyInput({ ...emptyFilters, from: "2024-12-31" })).toMatchObject({
      updated_from: new Date(2024, 11, 31).getTime(),
      updated_before: undefined,
    });
    expect(historyInput({ ...emptyFilters, from: "2024-04-30", to: "2024-04-29" })).toBeUndefined();
    expect(historyInput({ ...emptyFilters, to: "2023-02-29" })).toBeUndefined();
  });

  it("labels its controls and pages, and links directly to each run while retaining the Activity view", () => {
    const html = view();
    expect(html).toContain("Agent runs");
    expect(html).toMatch(/<label for="([^"]+)"[^>]*>Updated from<\/label><input id="\1"[^>]+type="date"/);
    expect(html).toMatch(/<label for="([^"]+)"[^>]*>Updated through<\/label><input id="\1"[^>]+type="date"/);
    expect(html).toMatch(/<label for="([^"]+)"[^>]*>Agent<\/label><button[^>]*role="combobox"[^>]*id="\1"/);
    expect(html).toMatch(/<label for="([^"]+)"[^>]*>Status<\/label><button[^>]*role="combobox"[^>]*id="\1"/);
    expect(html).toContain('href="/activity?view=runs&amp;panel=run%3Arun_0"');
    expect(html).toContain("Supply reviewer");
    expect(html).toContain("Failed");
    expect(html).toContain("Waiting");
    expect(html).toContain("Older runs");
    expect(html).not.toContain(`Supply review ${runPageSize + 1}`);
    expect(fixture.read).toHaveBeenCalledWith("runs.list", {
      ...historyInput(emptyFilters),
      before_id: undefined,
    });
  });

  it("can show run history to a viewer without audit access, and clears other workspaces' rows", () => {
    fixture.allowed.delete("activity.list");
    fixture.allowed.delete("receipts.list");
    fixture.allowed.delete("runs.get");
    fixture.view = "outside";
    expect(view()).toContain("Supply review 1");
    expect(view()).not.toContain("panel=run");
    fixture.workspace = "studio";
    const html = view();
    expect(html).toContain("No agent runs on this page");
    expect(html).not.toContain("Supply review");
    expect(
      fixture.read.mock.calls.map(([op]) => op).every((op) => ["agents.list", "runs.list"].includes(op)),
    ).toBe(true);
  });

  it("localizes the filters and results and reports when the engine needs an update for dates", () => {
    prefs.set({ ...originalPrefs, language: "hi" });
    const html = view();
    for (const word of ["एजेंट के रन", "रन फ़िल्टर करें", "इस तारीख से अपडेट हुए", "विफल", "पुराने रन"]) {
      expect(html).toContain(word);
    }
    fixture.operations.set("runs.list", {});
    expect(view()).toContain("तारीख के अनुसार रन फ़िल्टर करने के लिए Chausar अपडेट करें।");
  });
});
