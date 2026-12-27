import { useState, type RefObject } from "react";
import { History, Users, MessageSquare, Pin } from "lucide-react";
import { type Agent, useOp, useWorkspace, useHas } from "@/engine";
import { ChatUsage } from "@/features/chat/usage";
import { useChatMark } from "@/features/chat/mark-chat";
import { t } from "@/i18n";
import { Button, Dialog, Empty, ErrorNote, IconButton, Load, SearchField, Time, cx } from "@/kit";
import { useMay } from "@/shell/role";
import { Link } from "@/shell/router";
import { agentName, cleanText } from "./names";

type Props = { agent: Agent; returnTo: RefObject<HTMLElement | null>; close: () => void };
const page = 20;
const cap = 1000;

// Opening history must not open a transcript or mark anything read. Only
// fetch this workspace's chats with this agent when someone asks.
export function AgentHistory({ agent, returnTo, close }: Props) {
  const workspace = useWorkspace().id;
  const [search, change] = useState("");
  const [shown, show] = useState(page);
  const [selected, select] = useState<string>();
  const q = useOp(
    "conversations.list",
    { agent_id: agent.id, include_archived: true, limit: cap },
    { topics: ["messages", "runs"] },
  );
  const mayView = useMay("conversations.context");
  const context = useHas("conversations.context") && mayView;
  const action = useChatMark();
  const list = q.error
    ? []
    : (q.data ?? []).filter(
        (c) =>
          c.workspace_id === workspace &&
          (c.kind !== "work" || c.routine_run_id) &&
          c.agent_ids.includes(agent.id),
      );
  const visible = list.filter((c) => cleanText(c.title).toLowerCase().includes(search.trim().toLowerCase()));
  const detail = selected && list.find((c) => c.id === selected);
  // A single dialog owns Escape and focus at a time. Keep search and page
  // position in this parent while viewing the chosen chat’s usage.
  if (detail && context) return <ChatUsage chat={detail} close={() => select(undefined)} />;
  return (
    <Dialog
      open
      title={t("Chat history")}
      about={agentName(agent)}
      returnTo={returnTo}
      onOpenChange={(v) => !v && close()}
    >
      <SearchField
        value={search}
        onChange={(s) => {
          change(s);
          show(page);
        }}
        placeholder={t("Search chat titles")}
      />
      {q.error && q.data ? (
        <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
      ) : (
        <Load query={q}>
          {() => (
            <>
              {q.data?.length === cap && (
                <p className="mt-2 text-sm text-fg2">{t("Searching the first 1,000 chats, pinned first.")}</p>
              )}
              {!visible.length ? (
                <Empty
                  className="py-8"
                  title={search ? t("No matching chats") : t("No chats with this agent yet")}
                />
              ) : (
                <ul className="mt-3 divide-y divide-line">
                  {visible.slice(0, shown).map((c) => {
                    const label = cleanText(c.title) || t("New conversation");
                    const mark = action(c);
                    const Icon = c.kind === "group" ? Users : MessageSquare;
                    return (
                      <li key={c.id} className="flex min-w-0 items-center gap-1 py-1">
                        <Link
                          to={"/chat/" + c.id}
                          className="flex min-w-0 flex-1 items-center gap-2 rounded-lg px-1.5 py-2 hover:bg-hover"
                        >
                          <Icon size={16} className="shrink-0 text-mute" aria-hidden />
                          <span className="min-w-0 flex-1">
                            <span
                              className={cx("block truncate", c.unread ? "font-semibold" : "font-medium")}
                              title={label}
                              dir="auto"
                            >
                              {label}
                            </span>
                            <span className="flex flex-wrap items-center gap-x-2 text-xs text-fg2">
                              {c.pinned && <Pin size={12} aria-label={t("Pinned")} />}
                              <span>
                                {c.kind === "group"
                                  ? t("Team chat")
                                  : c.kind === "side"
                                    ? t("Side chat")
                                    : t("One agent")}
                              </span>
                              {c.state === "archived" && <span>{t("Archived")}</span>}
                              <Time at={c.last_at} />
                            </span>
                          </span>
                          {c.unread > 0 && (
                            <span
                              aria-label={t("{n} unread", { n: c.unread })}
                              className="nums rounded-full bg-accent-soft px-2 text-xs font-medium text-accent-text"
                            >
                              {c.unread}
                            </span>
                          )}
                        </Link>
                        {mark && (
                          <IconButton
                            size="sm"
                            icon={mark.icon}
                            label={mark.label}
                            disabled={mark.disabled}
                            onClick={mark.onSelect}
                          />
                        )}
                        {context && (
                          <IconButton
                            size="sm"
                            icon={History}
                            label={t("History and AI usage for {chat}", { chat: label })}
                            onClick={() => select(c.id)}
                          />
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
              {visible.length > shown && (
                <Button size="sm" className="mt-2" onClick={() => show((n) => n + page)}>
                  {t("Show more chats")}
                </Button>
              )}
            </>
          )}
        </Load>
      )}
    </Dialog>
  );
}
