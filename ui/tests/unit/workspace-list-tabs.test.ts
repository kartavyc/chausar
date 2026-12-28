import { afterEach, describe, expect, it } from "vitest";
import type { Conversation } from "@/contracts";
import { listedThreads, threadChannel } from "@/features/chat/thread-list";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";
import { panelMemory } from "@/shell/panel-layout";
import { tabKind } from "@/shell/panel-tabs";

const prefsBefore = prefs.get();
afterEach(() => prefs.set(prefsBefore));

function chat(id: string, overrides: Partial<Conversation> = {}): Conversation {
  return {
    id,
    workspace_id: "workshop",
    title: id,
    kind: "direct",
    state: "open",
    agent_ids: ["ash"],
    pinned: false,
    preview: "",
    unread: 0,
    queued: 0,
    active: [],
    last_at: 0,
    origin: "owner",
    created_at: 0,
    updated_at: 0,
    ...overrides,
  };
}

describe("workspace list tabs", () => {
  it("lists chats for the current agent and side threads for the current parent", () => {
    const current = chat("current");
    const sameAgent = chat("same-agent");
    const side = chat("side", { kind: "side", parent_id: current.id, agent_ids: ["birch"] });
    const sibling = chat("sibling", { kind: "side", parent_id: current.id });
    const rows = [
      current,
      sameAgent,
      side,
      sibling,
      chat("different-agent", { agent_ids: ["birch"] }),
      chat("different-parent", { kind: "side", parent_id: "somewhere-else" }),
      chat("different-workspace", { workspace_id: "studio", kind: "side", parent_id: current.id }),
      chat("archived", { state: "archived" }),
      chat("work", { kind: "work", parent_id: current.id }),
      chat("team", { kind: "group" }),
      chat("team-discussion", { kind: "group", channel_id: "team" }),
    ];
    expect(listedThreads(rows, current)).toEqual([sameAgent, side, sibling]);
    expect(listedThreads(rows, side)).toEqual([sibling, chat("different-agent", { agent_ids: ["birch"] })]);
  });

  it("lists only the current channel's discussions, including its archived discussions", () => {
    const channel = chat("team", { kind: "group" });
    const current = chat("current", { kind: "group", channel_id: channel.id });
    const archived = chat("archived", { kind: "group", channel_id: channel.id, state: "archived" });
    const active = chat("active", { kind: "group", channel_id: channel.id });
    const rows = [
      channel,
      current,
      archived,
      active,
      chat("outside", { kind: "group", channel_id: channel.id, workspace_id: "studio" }),
      chat("other", { kind: "group", channel_id: "another-team" }),
      chat("side", { kind: "side", parent_id: channel.id }),
    ];
    expect(threadChannel(channel)).toBe(channel.id);
    expect(threadChannel(current)).toBe(channel.id);
    expect(threadChannel(chat("imported", { kind: "group", origin: "history_import" }))).toBeUndefined();
    expect(listedThreads(rows, channel)).toEqual([current, archived, active]);
    expect(listedThreads(rows, current)).toEqual([archived, active]);
  });

  it("registers the underlying read permissions and retains each list in its own panel memory", () => {
    expect(tabKind("workspace-files")?.read).toBe("files.list");
    expect(tabKind("chat-threads")?.read).toBe("conversations.list");
    const memory = panelMemory();
    const files = { key: "workspace-files:workshop", title: "Workspace files", kept: true };
    const threads = { key: "chat-threads:current", title: "Threads", kept: false };
    const tabs = [files, threads];
    memory.save({ key: threads.key, groups: [{ id: 0, tabs, active: threads.key }] });
    memory.notes.set(files.key, { selection: "Reports" });
    expect(memory.load()?.groups[0]).toEqual({ id: 0, tabs, active: threads.key });
    expect(memory.notes.get(files.key)).toEqual({ selection: "Reports" });
    const otherRoom = panelMemory();
    expect(otherRoom.load()).toBeUndefined();
    expect(otherRoom.notes.get(files.key)).toBeUndefined();
  });

  it("localizes the list names and empty states in English and Hindi", () => {
    const labels = ["Workspace files", "Threads", "Discussions", "No threads here", "No discussions here"];
    prefs.set({ ...prefsBefore, language: "en" });
    expect(labels.map((label) => t(label))).toEqual(labels);
    prefs.set({ ...prefsBefore, language: "hi" });
    expect(labels.map((label) => t(label))).toEqual([
      "कार्यक्षेत्र की फ़ाइलें",
      "बातचीत की शृंखलाएँ",
      "चर्चाएँ",
      "यहाँ कोई बातचीत की शृंखला नहीं है",
      "यहाँ कोई चर्चा नहीं है",
    ]);
  });
});
