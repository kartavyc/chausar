import { describe, expect, it } from "vitest";
import type { Agent, Conversation, McpServer, McpTool, Policy } from "@/contracts";
import { connectionAllowance } from "@/features/chat/connection-review";
import { sameToolRule } from "@/features/connections/tool-allowance";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";

const workspace = "review-desk";
const agent = {
  id: "analyst",
  workspace_id: workspace,
  name: "Sample analyst",
  state: "active",
  hidden: false,
} as Agent;
const chat = {
  id: "direct-chat",
  workspace_id: workspace,
  origin: "owner",
  state: "open",
  kind: "direct",
  agent_ids: [agent.id],
} as Conversation;
const tool: McpTool = {
  tool: "mcp.notes.lookup",
  name: "lookup",
  access_id: "account-one-tool",
  definition: "lookup-shape",
  effect: "fetch",
  classified: true,
  input_schema: {},
  description: "Look up a word",
};
const server: McpServer = {
  id: "account-one",
  account_of: "notes",
  workspace_id: workspace,
  name: "notes",
  title: "Research notes",
  state: "ready",
  enabled: true,
  signed_in: true,
  own_client: false,
  tools: [tool],
  origin: "owner",
  transport: { kind: "http", url: "https://notes.example.invalid/mcp" },
  created_at: 1,
  updated_at: 2,
};
const review = { server, tool, recipient: { agent, chat } };
const current = { workspace, server, agent, chat };

describe("chat connection review", () => {
  it("localizes the review and the one-agent confirmation", () => {
    const before = prefs.get();
    try {
      prefs.set({ ...before, language: "hi" });
      expect(t("Review connected tools")).toBe("जुड़े हुए टूल की समीक्षा करें");
      expect(t("Allow for this agent only")).toBe("सिर्फ़ इस एजेंट को अनुमति दें");
      expect(t("Saved for {agent}", { agent: agent.name })).toBe("Sample analyst के लिए अनुमति सहेजी गई");
    } finally {
      prefs.set(before);
    }
  });

  it("builds the existing allowance for the exact tool, effect, account and agent", () => {
    const policy = connectionAllowance(review, current)!;
    expect(policy).toEqual({
      title: "MCP · mcp.notes.lookup · Sample analyst",
      rule: "allow",
      scope: { tools: [tool.tool], effects: ["fetch"], object_ids: [tool.access_id], agent_ids: [agent.id] },
    });
    const rule = { ...policy, limits: {}, enabled: true, origin: "owner" } as Policy;
    expect(sameToolRule(rule, tool, agent.id)).toBe(true);
    expect(sameToolRule(rule, tool, "another-agent")).toBe(false);
    expect(sameToolRule(rule, tool)).toBe(false);
    expect(sameToolRule({ ...rule, limits: { count_per_day: 2 } }, tool, agent.id)).toBe(false);
  });

  it("refuses a changed agent, workspace or conversation", () => {
    for (const replacement of [
      { workspace: "neighbor" },
      { agent: { ...agent, id: "different" } },
      { agent: { ...agent, workspace_id: "neighbor" } },
      { agent: { ...agent, name: "Renamed" } },
      { agent: { ...agent, updated_at: 3 } },
      { agent: { ...agent, state: "paused" as const } },
      { agent: { ...agent, state: "archived" as const } },
      { agent: { ...agent, hidden: true } },
      { agent: { ...agent, tools: ["mcp.other.*"] } },
      { chat: undefined },
      { chat: { ...chat, id: "elsewhere" } },
      { chat: { ...chat, updated_at: 3 } },
      { chat: { ...chat, agent_ids: ["different"] } },
      { chat: { ...chat, agent_ids: [agent.id, "different"], kind: "group" as const } },
      { chat: { ...chat, agent_access: "chat" as const } },
    ])
      expect(connectionAllowance(review, { ...current, ...replacement })).toBeUndefined();
  });

  it("refuses a changed, disconnected or reauthorized account even with the same tool name", () => {
    for (const replacement of [
      { id: "account-two" },
      { workspace_id: "neighbor" },
      { account_of: "different" },
      { enabled: false },
      { signed_in: false },
      { restricted: true },
      { updated_at: 3 },
      { reconnect_epoch: "needs-sign-in" },
      { state: "failed" as const },
      { tools: [] },
      { tools: [{ ...tool, access_id: "new-account-tool" }] },
      { tools: [{ ...tool, definition: "new-shape" }] },
      { tools: [{ ...tool, effect: "send" as const }] },
      { tools: [{ ...tool, classified: false }] },
    ])
      expect(
        connectionAllowance(review, { ...current, server: { ...server, ...replacement } }),
      ).toBeUndefined();
  });

  it("requires an owner classification and refuses effects without a standing allowance", () => {
    for (const replacement of [
      { classified: false },
      { access_id: null },
      { effect: "spend" as const },
      { effect: "delete" as const },
      { effect: "admin" as const },
    ])
      expect(connectionAllowance({ ...review, tool: { ...tool, ...replacement } }, current)).toBeUndefined();
  });
});
