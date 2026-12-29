import { useHasAll, useOp, useWorkspace } from "@/engine";
import { useCan } from "@/shell/role";
import { useCurrentRuns } from "./running";

const read = ["conversations.list", "conversations.get", "messages.list"] as const;
const topics = ["conversations", "messages", "runs"];

// Use the same page for the heading and the list. Pins come first on the
// server, so a full short page can't tell us which unread chat is newest.
export function useHomeActivity() {
  const can = useCan();
  const enabled = useHasAll(read) && read.every(can);
  const workspace = useWorkspace().id;
  const current = useCurrentRuns();
  const finished = useOp("runs.list", { limit: 60 }, { enabled: enabled && can("runs.list") });
  const short = useOp("conversations.list", { limit: 24 }, { topics, enabled });
  const more = enabled && short.data?.length === 24 && !short.error;
  const longer = useOp("conversations.list", {}, { topics, enabled: more });
  const chats = more ? longer : short;
  const shown =
    enabled && !chats.error
      ? (chats.data ?? [])
          .filter(
            (chat) =>
              chat.workspace_id === workspace &&
              chat.state !== "archived" &&
              (chat.kind !== "work" || chat.routine_run_id),
          )
          .sort((a, b) => b.last_at - a.last_at || b.id.localeCompare(a.id))
      : [];
  const unread = shown.filter((chat) => chat.unread > 0);
  const running = new Set([...current.working, ...current.pending].map((run) => run.conversation_id));
  const recent = shown
    .filter(
      (chat) => !running.has(chat.id) && (chat.title || chat.preview || chat.active.length || chat.unread),
    )
    .slice(0, 1);
  return {
    current,
    unread,
    recent,
    empty: enabled && chats.isSuccess && chats.data.length === 0 && !running.size,
    limited: chats.data?.length === 200,
    finished:
      finished.isEnabled && !finished.error
        ? (finished.data ?? []).filter((run) => run.workspace_id === workspace)
        : [],
    checks: [short, longer, current.runs, finished],
  };
}
export type HomeActivity = ReturnType<typeof useHomeActivity>;
