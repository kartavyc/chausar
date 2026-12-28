import type { Conversation, ConversationHistoryCursor, ConversationsList } from "@/contracts";
import { EngineError } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { t } from "@/i18n";

export const sideChatFilters = {
  side_chats: "All side chats",
  side_working: "Side chats with active work",
  side_open: "Open side chats",
  side_paused: "Paused side chats",
  side_archived: "Archived side chats",
} as const;

export type SideChatFilter = keyof typeof sideChatFilters;
export const isSideChatFilter = (value: string): value is SideChatFilter =>
  Object.hasOwn(sideChatFilters, value);

type ChatSummary = Pick<
  Conversation,
  "id" | "workspace_id" | "kind" | "title" | "parent_id" | "agent_ids" | "state" | "last_at" | "queued"
> & { active: Conversation["active"][number]["state"][] };

/** Page the engine's reader-scoped list before filtering for side chats. */
export async function readChatIndex(
  workspace: string,
  list: (input: ConversationsList) => Promise<Conversation[]>,
  limit = 200,
) {
  const index = new Map<string, ChatSummary>();
  let before: ConversationHistoryCursor | undefined;
  const cursors = new Set<string>();
  for (;;) {
    const page = await list({ include_archived: true, limit, history: { before } });
    for (const {
      id,
      workspace_id,
      kind,
      title,
      parent_id,
      agent_ids,
      state,
      last_at,
      queued,
      active,
    } of page) {
      if (workspace_id !== workspace) continue;
      if (kind !== "work") {
        index.set(id, {
          id,
          workspace_id,
          kind,
          title,
          parent_id,
          agent_ids,
          state,
          last_at,
          queued,
          active: active.map((run) => run.state),
        });
      }
    }
    const last = page.at(-1);
    if (page.length < limit || !last) return index;
    const { id, pinned, last_at } = last;
    const key = JSON.stringify([id, pinned, last_at]);
    if (cursors.has(key)) {
      throw new EngineError({ code: "conflict", message: t("The chat list changed. Try again.") });
    }
    cursors.add(key);
    before = { id, pinned, last_at };
  }
}

export function sideChatState(chat: Pick<ChatSummary, "state" | "active" | "queued">) {
  if (chat.state !== "open") return chat.state;
  if (chat.active.includes("blocked")) return "blocked";
  if (chat.active.includes("waiting")) return "waiting";
  if (chat.active.some((state) => state === "working" || state === "checking")) return "working";
  if (chat.active.length || chat.queued) return "queued";
  return "open";
}

const searchable = (text: string) => cleanText(text).normalize("NFC").toLocaleLowerCase();

export function sideChatRows(
  index: ReadonlyMap<string, ChatSummary>,
  { search, agent, filter }: { search: string; agent?: string; filter: SideChatFilter },
  canRead: (ids: readonly string[]) => boolean,
  nameOf: (id: string) => string,
) {
  const needle = searchable(search);
  return [...index.values()].flatMap((chat) => {
    if (chat.kind !== "side" || (agent && !chat.agent_ids.includes(agent)) || !canRead(chat.agent_ids))
      return [];
    const state = sideChatState(chat);
    if (filter === "side_archived" ? state !== "archived" : state === "archived") return [];
    if (filter === "side_paused" && state !== "paused") return [];
    if (filter === "side_open" && chat.state !== "open") return [];
    if (filter === "side_working" && (state === "open" || state === "paused")) return [];

    const parent = chat.parent_id ? index.get(chat.parent_id) : undefined;
    const source = parent && canRead(parent.agent_ids) ? parent : undefined;
    const sourceTitle = cleanText(source?.title);
    const names = chat.agent_ids.map(nameOf);
    const title = cleanText(chat.title) || t("On the side");
    if (needle && ![title, sourceTitle, ...names].some((text) => searchable(text).includes(needle)))
      return [];
    const to = source
      ? `/chat/${encodeURIComponent(source.id)}?panel=conversation:${encodeURIComponent(chat.id)}`
      : `/chat/${encodeURIComponent(chat.id)}`;
    return [{ id: chat.id, title, names, sourceTitle, state, to, lastAt: chat.last_at }];
  });
}
