import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import type { Conversation, Me, Run } from "@/contracts";
import RunPanel from "@/features/chat/run-panel";
import { RECONNECT } from "@/features/chat/provider-status";

const source = vi.hoisted(() => ({
  chat: {} as Conversation,
  run: {} as Run,
  me: {} as Me,
  failedRefresh: false,
  write: vi.fn(),
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "shop" }),
  useStatus: () => ({ state: "online" }),
  useAction: () => ({ mutate: source.write }),
  useHas: (op: string) => ["runs.get", "runs.stop", "runs.resume", "conversations.get"].includes(op),
  useOp: (op: string) => {
    if (op === "runs.get") return { data: source.run };
    if (op === "people.me") return { data: source.me };
    if (op === "conversations.get") return { data: source.chat, error: source.failedRefresh };
    return {};
  },
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ byId: new Map([["agent", { name: "Riya" }]]) }),
  useWho: () => ({ byId: new Map() }),
}));
vi.mock("@/shell/panel", async (load) => ({
  ...(await load<typeof import("@/shell/panel")>()),
  Panel: ({ children }: { children: ReactNode }) => <section>{children}</section>,
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  useNow: () => 100,
  Elapsed: () => null,
  Time: () => null,
}));

const render = () => renderToStaticMarkup(<RunPanel id="order" />);
beforeEach(() => {
  source.me = { role: "owner" };
  source.failedRefresh = false;
  const active = {
    id: "order",
    agent_id: "agent",
    state: "waiting" as const,
    turn: 3,
    waiting_for: [RECONNECT],
  };
  source.chat = {
    id: "chat",
    title: "Orders",
    workspace_id: "shop",
    agent_ids: ["agent"],
    active: [active],
  } as Conversation;
  source.run = {
    ...active,
    workspace_id: "shop",
    conversation_id: "chat",
    kind: "chat",
    choice: {},
    used: {},
    budget: {},
    plan: [{ state: "active", text: "Count the parcels" }],
    created_at: 1,
    started_at: 1,
    waiting: [
      { kind: "provider", title: RECONNECT, key: "provider:sample", id: "retry", created_at: 1, until: 3000 },
    ],
  } as unknown as Run;
});

it("offers Stop only for the matching active turn with chat access, without manually restarting a provider wait", () => {
  const html = render();
  expect(html).toMatch(/>Stop</);
  expect(html).toContain("Next check at");
  expect(html).toContain("Count the parcels");
  expect(html).not.toMatch(/Carry on|provider:sample|AI settings/);
  source.chat.active[0]!.turn++;
  expect(render()).not.toMatch(/>Stop</);
  source.chat.active[0]!.turn--;
  source.me = {
    role: "member",
    may: ["runs.get", "runs.stop", "conversations.get"],
    agents: { agent: "view" },
  };
  expect(render()).not.toMatch(/>Stop</);
  source.me.agents = { agent: "chat" };
  source.chat.agent_access = "view";
  expect(render()).not.toMatch(/>Stop</);
  source.chat.agent_access = "chat";
  expect(render()).toMatch(/>Stop</);
  source.failedRefresh = true;
  expect(render()).not.toMatch(/>Stop</);
  expect(source.write).not.toHaveBeenCalled();
});

it("keeps the recorded error and recovery readable without resume permission or diagnostics", () => {
  source.me = { role: "viewer", may: ["runs.get", "conversations.get"] };
  source.run = {
    ...source.run,
    state: "failed",
    waiting: [],
    error: {
      code: "not_found",
      message: "The order list is missing.",
      recovery: "Choose the current list.",
      detail: "private-log",
      data: { trace: "private-event" },
    },
  };
  const html = render();
  expect(html).toContain("The order list is missing.");
  expect(html).toContain("Choose the current list.");
  expect(html).not.toMatch(/private-|Carry on|>Stop</);
  expect(source.write).not.toHaveBeenCalled();
});
