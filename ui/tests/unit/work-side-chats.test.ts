import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Conversation, ConversationsList } from "@/contracts";
import { readChatIndex, sideChatRows, sideChatState } from "@/features/work/side-chat-data";
import { SideChatList } from "@/features/work/side-chat-list";
import { prefs } from "@/kit/prefs";

const workspace = "sample-workspace";
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: workspace }),
  useEngine: () => ({ call: vi.fn() }),
}));
vi.mock("@/kit/time", async (original) => ({
  ...(await original<typeof import("@/kit/time")>()),
  Time: () => null,
}));

const chat = (id: string, fields: Partial<Conversation> = {}): Conversation => ({
  id,
  workspace_id: workspace,
  kind: "side",
  title: id,
  state: "open",
  agent_ids: ["proofreader"],
  active: [],
  unread: 0,
  queued: 0,
  pinned: false,
  preview: "A transcript excerpt",
  last_at: 2,
  created_at: 1,
  updated_at: 2,
  origin: "owner",
  ...fields,
});

test("the Work index follows the conversation cursor past an entire page without side chats", async () => {
  const parent = chat("Paper orders", { kind: "direct", pinned: true });
  const direct = chat("Main", { kind: "group" });
  const side = chat("काग़ज़ का माप", { parent_id: parent.id });
  const list = vi.fn<(input: ConversationsList) => Promise<Conversation[]>>();
  list.mockResolvedValueOnce([parent, direct]).mockResolvedValueOnce([side]);
  const index = await readChatIndex(workspace, list, 2);
  expect(list.mock.calls.map(([input]) => input)).toEqual([
    { include_archived: true, limit: 2, history: {} },
    { include_archived: true, limit: 2, history: { before: { pinned: false, last_at: 2, id: direct.id } } },
  ]);
  expect(index.get(side.id)).not.toHaveProperty("preview");
  const read = () => true;
  const name = () => "Nila";
  for (const search of ["PAPER", "nila", "काग़ज़"]) {
    expect(sideChatRows(index, { search, filter: "side_chats" }, read, name)).toEqual([
      expect.objectContaining({ id: side.id, sourceTitle: parent.title, names: ["Nila"] }),
    ]);
  }
  expect(sideChatRows(index, { search: "transcript", filter: "side_chats" }, read, name)).toEqual([]);
});

test("side-chat rows honor agent scope and only link to a visible parent", async () => {
  const parent = chat("cnv_parent", { kind: "group", agent_ids: ["private"], title: "Private notes" });
  const side = chat("cnv_side", { parent_id: parent.id });
  const foreign = chat("cnv_other", { workspace_id: "other-workspace" });
  const work = chat("cnv_task", { kind: "work" });
  const index = await readChatIndex(workspace, async () => [parent, side, foreign, work]);
  const allow = (ids: readonly string[]) => ids.every((id) => id !== "private");
  const filter = { search: "", filter: "side_chats" } as const;
  const name = () => "Nila";
  expect(sideChatRows(index, filter, allow, name)).toEqual([
    expect.objectContaining({ id: side.id, sourceTitle: "", to: "/chat/cnv_side" }),
  ]);
  expect(sideChatRows(index, { ...filter, search: "Private notes" }, allow, name)).toEqual([]);
  expect(sideChatRows(index, { ...filter, agent: "private" }, allow, name)).toEqual([]);
  expect(sideChatRows(index, filter, () => false, name)).toEqual([]);
  expect(sideChatRows(index, filter, () => true, name)).toEqual([
    expect.objectContaining({ to: "/chat/cnv_parent?panel=conversation:cnv_side" }),
  ]);
});

test("open, paused, archived and active filters use the same states that rows display", async () => {
  const index = await readChatIndex(workspace, async () => [
    chat("recent"),
    chat("needs review", {
      active: [{ id: "run", agent_id: "proofreader", state: "blocked", turn: 1, waiting_for: [] }],
    }),
    chat("queued", { queued: 1 }),
    chat("paused", { state: "paused", queued: 1 }),
    chat("archived", { state: "archived" }),
  ]);
  const shown = (filter: Parameters<typeof sideChatRows>[1]["filter"]) =>
    sideChatRows(
      index,
      { search: "", filter },
      () => true,
      () => "Nila",
    ).map((row) => row.state);
  expect(shown("side_chats")).toEqual(["open", "blocked", "queued", "paused"]);
  expect(shown("side_working")).toEqual(["blocked", "queued"]);
  expect(shown("side_open")).toEqual(["open", "blocked", "queued"]);
  expect(shown("side_paused")).toEqual(["paused"]);
  expect(shown("side_archived")).toEqual(["archived"]);
  expect(sideChatState({ state: "open", active: ["checking"], queued: 1 })).toBe("working");
  expect(sideChatState({ state: "open", active: ["working", "waiting"], queued: 0 })).toBe("waiting");
});

test("a repeated cursor fails the read instead of showing incomplete search results", async () => {
  await expect(readChatIndex(workspace, async () => [chat("same")], 1)).rejects.toMatchObject({
    code: "conflict",
  });
});

test("the results show translated statuses and a link that opens the side chat beside its parent", async () => {
  const index = await readChatIndex(workspace, async () => [
    chat("cnv_main", { kind: "direct", title: "Paper orders" }),
    chat("cnv_side", { parent_id: "cnv_main", title: "Sample sizes", state: "paused" }),
  ]);
  const reader = { role: "viewer", device_id: "viewer", agents: { proofreader: "view" } } as const;
  const client = new QueryClient();
  client.setQueryData(["work.side-chats", workspace, reader.device_id, reader.role, reader.agents], index);
  const original = prefs.get();
  try {
    for (const [language, region, status] of [
      ["en", "Side chats", "Paused"],
      ["hi", "अलग चैट", "रुका है"],
    ] as const) {
      prefs.set((prev) => ({ ...prev, language }));
      const html = renderToStaticMarkup(
        createElement(
          QueryClientProvider,
          { client },
          createElement(SideChatList, { reader, search: "sample", filter: "side_chats", byId: new Map() }),
        ),
      );
      expect(html).toContain(`aria-label="${region}"`);
      expect(html).toContain(status);
      expect(html).toContain('href="/chat/cnv_main?panel=conversation:cnv_side"');
      expect(html).toContain("Sample sizes");
    }
  } finally {
    prefs.set(original);
    client.clear();
  }
});
