import { useState } from "react";
import { useOp, type Conversation } from "@/engine";
import { useCan } from "@/shell/role";
import { keepOpenUnread, listUnread, type ChatOrder } from "./chat-order";

/** Reading the open chat clears its badge immediately. Hold its place until leaving the chat. */
export function useOpenUnread(
  rows: Conversation[] | undefined,
  { id, scope, order, workspace }: { id?: string; scope: string; order: ChatOrder; workspace: string },
) {
  const canGet = useCan()("conversations.get");
  const [held, hold] = useState<string>();
  const key = id && (order === "unread_group" || order === "unread_first") ? scope : undefined;
  const fromPage = id ? rows?.find((row) => row.id === id) : undefined;
  const holdable = !fromPage || (!fromPage.pinned && fromPage.state !== "archived");
  const snapshot = key && holdable && (held === key || (fromPage && listUnread(fromPage))) ? key : undefined;
  if (snapshot !== held) hold(snapshot);

  // The chat can drop beyond the last fetched page as soon as it becomes read.
  // Reuse its current authorized read, with no title or count retained in the hold.
  const get = useOp(
    "conversations.get",
    { id: id ?? "" },
    {
      enabled: canGet && !!snapshot && !!rows && !fromPage,
      topics: ["messages", "devices", "workspaces", "privacy", "agents"],
    },
  );
  const current = fromPage ?? (canGet && !get.error ? get.data : undefined);
  const retain =
    !!snapshot &&
    current?.id === id &&
    current?.workspace_id === workspace &&
    !current.pinned &&
    current.state !== "archived" &&
    current.unread === 0;
  return {
    rows: rows && current && retain ? keepOpenUnread(rows, current) : rows,
    retainedId: retain ? id : undefined,
  };
}
