import { describe, expect, it } from "vitest";
import type { Agent, Conversation } from "@/contracts";
import {
  compactAgents,
  folderName,
  groupAgentsByFolder,
  pickLatestConversation,
} from "@/shell/agent-folders";
import {
  clearChatAgentFilter,
  getChatAgentFilter,
  setChatAgentFilter,
  subscribeChatAgentFilter,
} from "@/features/chat/chat-filter";

function makeAgent(overrides: Partial<Agent> & { id: string; name: string }): Agent {
  return {
    workspace_id: "ws_1",
    lead: false,
    pinned: false,
    hidden: false,
    position: 0,
    state: "active",
    origin: "owner",
    activity: "idle",
    unread: 0,
    created_at: 1,
    updated_at: 1,
    ...overrides,
  };
}

function makeChat(overrides: Partial<Conversation> & { id: string; title: string }): Conversation {
  return {
    workspace_id: "ws_1",
    kind: "direct",
    state: "open",
    agent_ids: ["agt_1"],
    pinned: false,
    preview: "",
    unread: 0,
    queued: 0,
    active: [],
    last_at: 100,
    origin: "owner",
    created_at: 1,
    updated_at: 1,
    ...overrides,
  };
}

describe("agent folder grouping", () => {
  it("sanitizes folder names against direction overrides and extra whitespace", () => {
    expect(folderName("  \u202eSales\u200b  Team\n")).toBe("Sales Team");
    expect(folderName("   ")).toBe("");
    expect(folderName(null)).toBe("");
  });

  it("groups visible active-workspace agents by sorted folder while excluding hidden, archived and other workspaces", () => {
    const agents = [
      makeAgent({ id: "lead", name: "Chausar", lead: true }),
      makeAgent({ id: "ops_1", name: "Neena", folder: "Operations", unread: 2 }),
      makeAgent({ id: "des_1", name: "Ira", folder: "Design", activity: "working" }),
      makeAgent({ id: "des_2", name: "Dev", folder: " Design ", unread: 3 }),
      makeAgent({ id: "hid", name: "Hidden", folder: "Design", hidden: true }),
      makeAgent({ id: "arc", name: "Archived", folder: "Design", state: "archived" }),
      makeAgent({ id: "other", name: "Stranger", folder: "Design", workspace_id: "ws_2" }),
      makeAgent({ id: "paused", name: "Rhea", folder: "Operations", state: "paused", activity: "working" }),
    ];

    const grouped = groupAgentsByFolder(agents, "ws_1");
    expect(grouped.ungrouped.map((a) => a.id)).toEqual(["lead"]);
    expect(grouped.folders.map((f) => f.folder)).toEqual(["Design", "Operations"]);
    expect(grouped.folders[0]?.agents.map((a) => a.id)).toEqual(["des_1", "des_2"]);
    expect(grouped.folders[0]?.unread).toBe(3);
    expect(grouped.folders[0]?.working).toBe(true);
    expect(grouped.folders[1]?.agents.map((a) => a.id)).toEqual(["ops_1", "paused"]);
    expect(grouped.folders[1]?.unread).toBe(2);
    // A paused agent never marks a folder as actively working.
    expect(grouped.folders[1]?.working).toBe(false);
  });

  it("picks the newest non-archived non-work conversation even when an older chat is pinned", () => {
    const chats = [
      makeChat({ id: "c_pin", title: "Old pinned", agent_ids: ["agt_1"], pinned: true, last_at: 200 }),
      makeChat({ id: "c_new", title: "Latest unpinned", agent_ids: ["agt_1"], pinned: false, last_at: 500 }),
      makeChat({
        id: "c_arc",
        title: "Archived newer",
        agent_ids: ["agt_1"],
        state: "archived",
        last_at: 900,
      }),
      makeChat({ id: "c_work", title: "Background work", agent_ids: ["agt_1"], kind: "work", last_at: 950 }),
      makeChat({
        id: "c_ws2",
        title: "Other workspace",
        agent_ids: ["agt_1"],
        workspace_id: "ws_2",
        last_at: 999,
      }),
      makeChat({ id: "c_other", title: "Other agent", agent_ids: ["agt_2"], last_at: 999 }),
    ];

    expect(pickLatestConversation(chats, "ws_1", "agt_1")?.id).toBe("c_new");
    expect(pickLatestConversation(chats, "ws_1", "agt_missing")).toBeUndefined();
  });

  it("keeps compact slices bounded while preserving active, pinned, unread and working agents", () => {
    const agents = Array.from({ length: 10 }, (_, i) =>
      makeAgent({
        id: `a_${i}`,
        name: `Agent ${i}`,
        unread: i === 8 ? 1 : 0,
        activity: i === 9 ? "working" : "idle",
      }),
    );

    const { shown, hiddenCount } = compactAgents(agents, 4, "a_7");
    expect(shown.map((a) => a.id)).toEqual(["a_0", "a_1", "a_2", "a_3", "a_7", "a_8", "a_9"]);
    expect(hiddenCount).toBe(3);
  });
});

describe("in-memory chat agent filter", () => {
  it("scopes the filter to one server and workspace and clears cleanly", () => {
    clearChatAgentFilter();
    let ticks = 0;
    const stop = subscribeChatAgentFilter(() => ticks++);

    setChatAgentFilter("srv_1", "ws_a", "agt_1");
    expect(getChatAgentFilter("srv_1", "ws_a")).toBe("agt_1");
    expect(getChatAgentFilter("srv_1", "ws_b")).toBeNull();
    expect(getChatAgentFilter("srv_2", "ws_a")).toBeNull();
    expect(ticks).toBe(1);

    clearChatAgentFilter();
    expect(getChatAgentFilter("srv_1", "ws_a")).toBeNull();
    expect(ticks).toBe(2);
    stop();
  });
});
