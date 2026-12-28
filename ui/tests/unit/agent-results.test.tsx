import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import AgentResultsScreen from "@/features/files/agent-results";
import { agentResultInput, emptyResultFilters } from "@/features/files/agent-result-filters";
import { type AgentArtifact, ArtifactPreview } from "@/features/files/agent-result-preview";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  allowed: new Set<string>(),
  supported: new Set<string>(),
  refetching: false,
  read: vi.fn(),
  result: undefined as unknown,
  resultError: undefined as unknown,
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "studio" }),
  useHas: (op: string) => fixture.supported.has(op),
  useEngine: () => ({}),
  useFiles: () => ({ saveLink: vi.fn() }),
  useCall: () => vi.fn(),
  useEvents: () => undefined,
  opQuery: (_engine: unknown, workspace: string, op: string, input: unknown) => {
    fixture.read(workspace, op, input);
    return { queryKey: [op, workspace, input] };
  },
  useOp: () => ({
    data: [{ id: "agt_a", name: "First reviewer", workspace_id: "studio" }],
  }),
}));
vi.mock("@/shell/role", () => ({
  useMay: (op: string) => fixture.allowed.has(op),
  useCan: () => (op: string) => fixture.allowed.has(op),
}));
vi.mock("@/features/chat/file-preview", () => ({
  FilePreview: ({ preview }: { preview: { text: string } }) => <p>{preview.text}</p>,
}));
vi.mock("@tanstack/react-query", async (original) => ({
  ...(await original<typeof import("@tanstack/react-query")>()),
  useQuery: () => ({ data: fixture.result, error: fixture.resultError, isFetching: fixture.refetching }),
  useInfiniteQuery: () => ({
    data: {
      pages: [
        {
          items: [
            {
              key: "file-item",
              name: "Budget.csv",
              agent_id: "agt_a",
              agent_name: "First reviewer",
              agent_lead: false,
              conversation_id: "cnv_budget",
              conversation_title: "Review budget",
              message_id: "msg_budget",
              created_at: Date.UTC(2024, 2, 10, 12),
              target: {
                kind: "file",
                id: "file_budget",
                version: 1,
                size: 30,
                mime: "text/csv",
                sha256: "hash",
              },
            },
            {
              key: "chart-item",
              name: "Stock by week",
              agent_id: "agt_a",
              agent_name: "First reviewer",
              agent_lead: false,
              conversation_id: "cnv_stock",
              conversation_title: "Inventory",
              message_id: "msg_stock",
              created_at: Date.UTC(2024, 2, 10, 8),
              target: { kind: "chart", part: 0, path: [], sha256: "chart-hash" },
            },
          ],
        },
      ],
    },
    hasNextPage: true,
    isRefetching: fixture.refetching,
  }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Page: ({ children, title }: Pick<ComponentProps<typeof import("@/kit").Page>, "children" | "title">) => (
    <main>
      <h1>{title}</h1>
      {children}
    </main>
  ),
  Time: ({ at }: { at: number }) => <time dateTime={new Date(at).toISOString()} />,
  Dialog: ({
    title,
    children,
  }: Pick<ComponentProps<typeof import("@/kit").Dialog>, "title" | "children">) => (
    <section aria-label={title}>{children}</section>
  ),
}));

function screen() {
  return renderToStaticMarkup(<AgentResultsScreen />);
}

const originalPrefs = prefs.get();
beforeEach(() => {
  fixture.allowed = new Set([
    "files.agent_results",
    "files.agent_result",
    "agents.list",
    "messages.get",
    "conversations.get",
  ]);
  fixture.supported = new Set(fixture.allowed);
  fixture.refetching = false;
  fixture.result = undefined;
  fixture.resultError = undefined;
  fixture.read.mockClear();
  prefs.set({ ...originalPrefs, language: "en" });
  return () => prefs.set(originalPrefs);
});

describe("Agent results", () => {
  it("combines name and agent with a half-open local time range across clock changes", () => {
    for (const [label, year, month, day] of [
      ["2024-03-10", 2024, 2, 10],
      ["2024-11-03", 2024, 10, 3],
    ] as const) {
      expect(agentResultInput({ query: "  budget  ", agent: "agt_a", from: label, through: label })).toEqual({
        query: "budget",
        agent_id: "agt_a",
        created_from: new Date(year, month, day).getTime(),
        created_before: new Date(year, month, day + 1).getTime(),
        limit: 30,
      });
    }
  });

  it("validates calendar dates and keeps single-sided filters", () => {
    expect(agentResultInput({ ...emptyResultFilters, through: "2024-02-29" })?.created_before).toBe(
      new Date(2024, 2, 1).getTime(),
    );
    expect(agentResultInput({ ...emptyResultFilters, from: "2024-12-31" })?.created_from).toBe(
      new Date(2024, 11, 31).getTime(),
    );
    expect(agentResultInput({ ...emptyResultFilters, through: "2023-02-29" })).toBeUndefined();
    expect(
      agentResultInput({ ...emptyResultFilters, from: "2024-03-02", through: "2024-03-01" }),
    ).toBeUndefined();
  });

  it("labels the filters, opens actual results and links directly to both source messages", () => {
    const html = screen();
    expect(html).toContain('aria-label="Search result names"');
    expect(html).toMatch(/<label for="([^"]+)"[^>]*>Created from<\/label><input id="\1"[^>]+type="date"/);
    expect(html).toMatch(/<label for="([^"]+)"[^>]*>Created through<\/label><input id="\1"[^>]+type="date"/);
    expect(html).toContain('href="/chat/cnv_budget?message=msg_budget"');
    expect(html).toContain('href="/chat/cnv_stock?message=msg_stock"');
    expect(html).toContain('aria-label="Go to source message in Inventory"');
    expect(html).toContain('aria-label="Open result Budget.csv"');
    expect(html).toContain("Load more results");
    expect(fixture.read).toHaveBeenCalledWith(
      "studio",
      "files.agent_results",
      agentResultInput(emptyResultFilters),
    );
  });

  it("hides unavailable actions, revalidating rows and unsupported or forbidden index reads", () => {
    fixture.allowed.delete("files.agent_result");
    expect(screen()).not.toContain('aria-label="Open result Budget.csv"');
    expect(screen()).not.toContain('aria-label="Open result Stock by week"');
    fixture.refetching = true;
    expect(screen()).not.toContain("Budget.csv");
    fixture.allowed.delete("files.agent_results");
    fixture.read.mockClear();
    expect(screen()).toContain("Agent results are unavailable here.");
    expect(fixture.read).not.toHaveBeenCalled();
    fixture.allowed.add("files.agent_results");
    fixture.supported.delete("files.agent_results");
    expect(screen()).toContain("Agent results are unavailable here.");
    expect(fixture.read).not.toHaveBeenCalled();
  });

  it("shows Hindi controls and source links", () => {
    prefs.set({ ...originalPrefs, language: "hi" });
    const html = screen();
    for (const text of ["एजेंट के नतीजे", "नतीजों के नाम खोजें", "इस तारीख तक बने", "संदेश पर जाएँ"])
      expect(html).toContain(text);
  });

  it("opens the saved revision only while its exact file is still in the readable source", () => {
    const item: AgentArtifact = {
      key: "file-item",
      agent_id: "agt_a",
      agent_name: "First reviewer",
      agent_lead: false,
      conversation_id: "cnv_budget",
      conversation_title: "Review budget",
      message_id: "msg_budget",
      name: "Budget.md",
      created_at: Date.UTC(2024, 2, 10, 12),
      target: {
        kind: "file",
        id: "file_budget",
        version: 1,
        sha256: "first",
        mime: "text/markdown",
        size: 30,
      },
    };
    const filePreview = {
      kind: "markdown",
      text: "First saved copy",
      url: "/files/file_budget?ws=studio&v=1&link=reviewed",
      file: { id: "file_budget", workspace_id: "studio", state: "live", version: 1, sha256: "first" },
    };
    fixture.result = { kind: "file", preview: filePreview };
    const preview = () => renderToStaticMarkup(<ArtifactPreview item={item} topics={[]} close={vi.fn()} />);
    expect(preview()).toContain("First saved copy");
    expect(fixture.read).toHaveBeenCalledExactlyOnceWith("studio", "files.agent_result", {
      key: item.key,
      name: item.name,
      agent_id: item.agent_id,
      conversation_id: item.conversation_id,
      message_id: item.message_id,
      target: item.target,
    });

    fixture.refetching = true;
    expect(preview()).not.toContain("First saved copy");
    fixture.refetching = false;
    fixture.result = {
      kind: "file",
      preview: { ...filePreview, file: { ...filePreview.file, version: 2, sha256: "later" } },
    };
    expect(preview()).toContain("This result is no longer available.");
  });
});
