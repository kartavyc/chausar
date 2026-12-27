/** A single status-only query for the current list. Reading a chat does not
 * mark its separate task results as reviewed. */
import { Layers3 } from "lucide-react";
import type { ChatActivity, ChatJobFocus, Conversation } from "@/contracts";
import { useHasAll, useOp, useStatus } from "@/engine";
import { t, tn } from "@/i18n";
import { cx, store, useStore } from "@/kit";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";

export const seen = store<Record<string, string>>("chausar.chat-task-reviews", {});
export type Activity = ChatActivity & { fresh: boolean };

export function useJobActivity(chats: Conversation[], key: (area: string) => string) {
  const can = useCan();
  const online = useStatus().state === "online";
  const allowed =
    useHasAll(["tasks.chat_activity", "tasks.chat_jobs"]) &&
    can("tasks.chat_activity") &&
    can("tasks.chat_jobs") &&
    can("tasks.get") &&
    can("conversations.get");
  // Keep the query key stable when a message changes the order of the list.
  const ids = chats
    .filter((c) => c.state !== "archived" && (c.kind === "direct" || c.kind === "group"))
    .slice(0, 200)
    .map((c) => c.id)
    .sort();
  const enabled = online && allowed && ids.length > 0;
  const q = useOp(
    "tasks.chat_activity",
    { ids },
    { enabled, topics: ["agents", "conversations", "devices", "privacy"] },
  );
  const reviewed = useStore(seen);
  const rows = new Map<string, Activity>();
  if (enabled && q.data && !q.error) {
    for (const item of q.data) {
      const scope = key("jobs:" + item.id);
      const fresh = item.recent.some((job) => reviewed[scope + job.id] !== job.revision);
      rows.set(item.id, { ...item, fresh });
    }
  }
  return rows;
}

export function JobLink({
  activity: a,
  chat,
  compact,
  current,
  onOpen,
}: {
  activity: Activity;
  chat: Conversation;
  compact: boolean;
  current: boolean;
  onOpen?: () => void;
}) {
  const focus: ChatJobFocus = a.attention ? "attention" : a.fresh || !a.active ? "completed" : "active";
  const status = a.attention
    ? t("Needs your help")
    : a.fresh
      ? t("New result")
      : a.active
        ? tn(a.active, "1 open task", "{n} open tasks")
        : tn(a.completed, "1 finished task", "{n} finished tasks");
  const query = new URLSearchParams(current ? window.location.search : "");
  query.set("jobs", focus);
  const label = t("Tasks in {chat}", { chat: chat.title || t("New conversation") }) + " · " + status;
  return (
    <Link
      to={"/chat/" + chat.id + "?" + query.toString()}
      onClick={onOpen}
      aria-label={label}
      title={label}
      className={cx(
        "relative z-10 inline-flex items-center gap-1 rounded px-1 py-0.5 text-xs hover:bg-hover focus-visible:outline-2 focus-visible:outline-focus",
        compact ? "shrink-0" : "min-w-0",
        a.attention ? "text-wait-strong" : a.fresh ? "font-medium text-link" : "text-fg2",
      )}
    >
      <Layers3 aria-hidden size={14} className="shrink-0" />
      {compact ? (
        a.fresh && <span aria-hidden className="size-1.5 rounded-full bg-link" />
      ) : (
        <span className="truncate">{status}</span>
      )}
    </Link>
  );
}
