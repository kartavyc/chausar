import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { AgentRecords } from "@/features/records/agent-records";
import { ArchivedTables } from "@/features/records/table-archive";
import { TipProvider } from "@/kit";

const state = vi.hoisted(() => ({
  selected: "",
  loading: false,
  removed: false,
  host: true,
  creator: { id: "agt_123456", workspace_id: "ws", name: "Mira", role: "Events" },
  recipient: { id: "agt_789012", workspace_id: "ws", name: "Mira", role: "Accounts" },
}));

vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ id: "host", url: "local" }),
  useWorkspace: () => ({ id: "ws", name: "Studio" }),
  useHasAll: () => true,
  useHas: () => true,
  useStatus: () => ({ state: "online" }),
  useAction: () => ({}),
  useOp: (name: string, input: { include_archived?: boolean }) => {
    if (name === "people.me") return { data: { role: "owner", host_owner: state.host } };
    if (name === "agents.list")
      return { data: state.removed ? [state.recipient] : [state.creator, state.recipient] };
    if (name === "objects.table_links")
      return {
        data: { workspace_id: "ws", eligible: [], tables: { old: { recipients: [state.recipient.id] } } },
      };
    if (name === "objects.types") {
      if (state.loading) return {};
      const active = { name: "live", plural: "Studios", fields: [], schema_agent_id: state.creator.id };
      const archived = { ...active, name: "old", table_archived_at: 1700000000000 };
      return { data: input.include_archived ? [active, archived] : [active] };
    }
    throw new Error(name);
  },
}));

vi.mock("@/shell/router", () => ({
  go: vi.fn(),
  Link: ({ children, to }: { children: ReactNode; to: string }) => <a href={to}>{children}</a>,
  useQueryValue: () => [state.selected],
}));
vi.mock("@/features/records/screen", () => ({ RecordTable: () => <table /> }));

function settings(agent = state.creator) {
  return renderToStaticMarkup(
    <TipProvider>
      <AgentRecords agent={agent as Agent} />
    </TipProvider>,
  );
}

beforeEach(() => {
  Object.assign(state, { selected: "", loading: false, removed: false, host: true });
});

it("separates namesake tables and keeps archived rows and new sharing out of settings", () => {
  const list = settings();
  expect(list).toContain("Studios · live");
  expect(list).toContain("Archived tables");
  expect(list).toContain("Studios · old");
  state.selected = "old";
  const detail = settings();
  expect(detail).toContain("Restore table");
  expect(detail).toContain("Remove link");
  expect(detail).not.toContain("Share table");
  expect(detail).not.toContain("<table");
  expect(settings(state.recipient)).toContain("This table is unavailable.");
  state.selected = "live";
  expect(settings()).toContain("Archive table");
  state.host = false;
  expect(settings()).not.toContain("Archive table");
});

it("offers recovery without giving the deleted creator's namesake a table", () => {
  state.removed = true;
  expect(settings(state.recipient)).not.toContain("Archived tables");
  const gallery = renderToStaticMarkup(
    <TipProvider>
      <ArchivedTables />
    </TipProvider>,
  );
  expect(gallery).toContain("Agent no longer here");
  expect(gallery).toContain("Restore table");
  expect(gallery).not.toContain("Accounts");
});

it("does not show stale controls or a false empty list while loading", () => {
  state.loading = true;
  const list = settings();
  expect(list).not.toContain("has not made");
  expect(list).not.toContain("Archived tables");
  state.selected = "old";
  expect(settings()).not.toContain("Restore table");
});
