import { useState, type RefObject } from "react";
import { History, Users, MessageSquare, Pin } from "lucide-react";
import { type Agent, useHas, useWorkspace } from "@/engine";
import { useChatMark } from "@/features/chat/mark-chat";
import { ChatAlertButton } from "@/features/chat/chat-alert-control";
import { t } from "@/i18n";
import { Button, Dialog, Empty, ErrorNote, IconButton, SearchField, Time, Waiting, cx } from "@/kit";
import { useMay } from "@/shell/role";
import { Link } from "@/shell/router";
import { HistoryChat } from "./history-chat";
import { historyPageSize, useHistoryPages } from "./history-pages";
import { agentName, cleanText } from "./names";

type Props = { agent: Agent; returnTo: RefObject<HTMLElement | null>; close: () => void };

// Opening history does not open a transcript or mark anything read.
export function AgentHistory({ agent, returnTo, close }: Props) {
  const workspace = useWorkspace().id;
  const [search, change] = useState("");
  const [shown, show] = useState(historyPageSize);
  const [selected, select] = useState<string>();
  const title = search.trim().toLowerCase();
  const { list, query, pages, paged, limited } = useHistoryPages(workspace, agent.id, title);
  const mayView = useMay("conversations.context");
  const context = useHas("conversations.context") && mayView;
  const action = useChatMark();
  const detail = selected && list.find((c) => c.id === selected);
  // One dialog owns Escape and focus. Keep the search and pages when it closes.
  if (detail && context) {
    return <HistoryChat key={detail.id} chat={detail} agent={agent} back={() => select(undefined)} />;
  }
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
          show(historyPageSize);
        }}
        placeholder={t("Search chat titles")}
      />
      {limited && <p className="mt-2 text-sm text-fg2">{t("Update this engine to search older chats.")}</p>}
      {query.isPending ? (
        <Waiting />
      ) : !query.error ? (
        <>
          {!list.length ? (
            <Empty
              className="py-8"
              title={title ? t("No matching chats") : t("No chats with this agent yet")}
            />
          ) : (
            <ul className="mt-3 divide-y divide-line">
              {(paged ? list : list.slice(0, shown)).map((c) => {
                const label = cleanText(c.title) || t("New conversation");
                const mark = action(c);
                const Icon = c.kind === "group" ? Users : MessageSquare;
                return (
                  <li key={c.id} className="flex min-w-0 items-center gap-1 py-1">
                    <Link
                      to={"/chat/" + c.id}
                      onClick={(event) => {
                        if (!event.metaKey && !event.ctrlKey && !event.shiftKey && event.button === 0)
                          close();
                      }}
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
                    <ChatAlertButton chat={c} />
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
          {(paged ? pages.hasNextPage : list.length > shown) && (
            <Button
              size="sm"
              className="mt-2"
              busy={paged && pages.isFetching}
              onClick={() => {
                if (paged) void pages.fetchNextPage();
                else show((n) => n + historyPageSize);
              }}
            >
              {t("Show more chats")}
            </Button>
          )}
        </>
      ) : null}
      {query.error && <ErrorNote error={query.error} onRetry={() => void query.refetch()} />}
    </Dialog>
  );
}
