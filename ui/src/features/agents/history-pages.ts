import { useInfiniteQuery } from "@tanstack/react-query";
import { type Conversation, type Input, opQuery, useEngine, useOp, useOperations } from "@/engine";
import { cleanText } from "./names";

export const historyPageSize = 20;
const legacyLimit = 1000;

type Cursor = Pick<Conversation, "id" | "pinned" | "last_at">;
type HistoryInput = Input<"conversations.list"> & {
  history: { title: string; before: Cursor | null };
};

export function useHistoryPages(workspace: string, agent: string, title: string) {
  const engine = useEngine();
  const schema = useOperations().data?.get("conversations.list")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const paged = !!schema?.properties?.history;
  const input = { agent_id: agent, include_archived: true };
  const topics = ["messages", "runs", "devices", "privacy"];
  const queryFor = (before: Cursor | null) => {
    const request: HistoryInput = {
      ...input,
      limit: historyPageSize + 1,
      history: { title, before },
    };
    return opQuery(engine, workspace, "conversations.list", request, topics);
  };
  const pages = useInfiniteQuery({
    ...queryFor(null),
    enabled: paged,
    initialPageParam: null as Cursor | null,
    queryFn: ({ pageParam, signal }) => queryFor(pageParam).queryFn({ signal }),
    getNextPageParam: (rows) => {
      const last = rows[historyPageSize - 1];
      if (last && rows.length > historyPageSize) {
        const { id, pinned, last_at } = last;
        return { id, pinned, last_at };
      }
    },
  });
  // Keep the history available on engines that predate the new list fields.
  const recent = useOp("conversations.list", { ...input, limit: legacyLimit }, { enabled: !paged, topics });
  const query = paged ? pages : recent;
  const rows = query.error
    ? []
    : paged
      ? (pages.data?.pages.flatMap((rows) => rows.slice(0, historyPageSize)) ?? [])
      : (recent.data ?? []).filter((chat) => cleanText(chat.title).toLowerCase().includes(title));
  const list = [
    ...new Map(
      rows
        .filter(
          (chat) =>
            chat.workspace_id === workspace &&
            (chat.kind !== "work" || chat.routine_run_id) &&
            chat.agent_ids.includes(agent),
        )
        .map((chat) => [chat.id, chat]),
    ).values(),
  ];
  return {
    list,
    query,
    pages,
    paged,
    limited: !paged && recent.data?.length === legacyLimit,
  };
}
