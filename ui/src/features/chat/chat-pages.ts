import { useInfiniteQuery } from "@tanstack/react-query";
import {
  type Conversation,
  type EngineError,
  type Input,
  opQuery,
  useEngine,
  useHas,
  useOp,
  useOperations,
  useWorkspace,
} from "@/engine";
import { useCan } from "@/shell/role";
import { type ChatOrder, orderCursor, useChatOrder } from "./chat-order";

const topics = ["devices", "workspaces", "privacy", "agents"];
type ListInput = Pick<Input<"conversations.list">, "agent_id" | "channel_id" | "include_archived">;
type Cursor = ReturnType<typeof orderCursor>;
type OrderedInput = Input<"conversations.list"> & {
  history: { order?: ChatOrder; before?: Cursor };
};

export function useChatOrderSupport() {
  const operations = useOperations();
  const schema = operations.data?.get("conversations.list")?.input_schema as
    | {
        properties?: Record<string, unknown>;
        $defs?: { ConversationHistoryQuery?: { properties?: Record<string, unknown> } };
      }
    | undefined;
  return {
    paged: !!schema?.properties?.history,
    supported: !!schema?.$defs?.ConversationHistoryQuery?.properties?.order,
    ready: !!operations.data,
  };
}

export function useChatPages(input: ListInput, enabled = true) {
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const can = useCan();
  const has = useHas("conversations.list");
  const { paged, supported } = useChatOrderSupport();
  const preferred = useChatOrder();
  const order = supported ? preferred : "recent";
  const allowed = enabled && has && can("conversations.list");
  const wide = input.agent_id || input.channel_id || input.include_archived;
  // Keep the previous first-page search reach. Reserve one row for the next-page check.
  const pageSize = wide ? 999 : 200;
  const visible = (rows: Conversation[]) => [
    ...new Map(rows.filter((row) => row.workspace_id === workspace).map((row) => [row.id, row])).values(),
  ];
  const queryFor = (before?: Cursor) => {
    const request: OrderedInput = {
      ...input,
      limit: pageSize + 1,
      history: { ...(order !== "recent" ? { order } : {}), before },
    };
    return opQuery(engine, workspace, "conversations.list", request, topics);
  };
  const pages = useInfiniteQuery<
    Conversation[],
    EngineError,
    Conversation[],
    readonly unknown[],
    Cursor | undefined
  >({
    ...queryFor(),
    enabled: allowed && paged,
    initialPageParam: undefined,
    queryFn: ({ pageParam, signal }) => queryFor(pageParam).queryFn({ signal }),
    getNextPageParam: (rows) =>
      rows.length > pageSize ? orderCursor(rows[pageSize - 1]!, order) : undefined,
    select: (data) => visible(data.pages.flatMap((rows) => rows.slice(0, pageSize))),
  });
  const legacy = useOp(
    "conversations.list",
    { ...input, ...(wide ? { limit: 1000 } : {}) },
    { enabled: allowed && !paged, topics, select: visible },
  );
  const query = paged ? pages : legacy;
  return { order, rows: allowed && !query.error ? query.data : undefined, query, pages };
}
