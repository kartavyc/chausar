import { Pin } from "lucide-react";
import { type Conversation, useHas, useHasAll, useOp, useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Empty, ErrorNote, List, Row, Waiting } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { openPanel, Panel } from "@/shell/panel";
import { usePanelNotes } from "@/shell/panel-tabs";
import { useCan } from "@/shell/role";
import { usePath } from "@/shell/router";
import { ChatAlertButton } from "./chat-alert-control";
import { ChatPageMore } from "./chat-page-more";
import { useChatPages } from "./chat-pages";
import { listedThreads, threadChannel } from "./thread-list";

export default function ThreadsPanel({ id }: PanelProps) {
  const workspace = useWorkspace().id;
  const current = usePath("/chat/:id")?.id === id;
  const can = useCan();
  const supported = useHasAll(["conversations.get", "conversations.list"]);
  const allowed = current && supported && can("conversations.get") && can("conversations.list");
  const anchor = useOp(
    "conversations.get",
    { id },
    { enabled: allowed, topics: ["agents", "devices", "workspaces"] },
  );
  const wrongWorkspace = anchor.data !== undefined && anchor.data.workspace_id !== workspace;
  const chat = allowed && !anchor.error && !wrongWorkspace ? anchor.data : undefined;
  const title = chat && threadChannel(chat) ? t("Discussions") : t("Threads");
  return (
    <Panel title={title} tabTitle={chat ? title : null}>
      {chat ? (
        <Threads chat={chat} />
      ) : !allowed || wrongWorkspace ? (
        <Empty title={t("This cannot be shown here yet")} />
      ) : anchor.error ? (
        <ErrorNote error={anchor.error} onRetry={() => void anchor.refetch()} />
      ) : (
        <Waiting />
      )}
    </Panel>
  );
}

function Threads({ chat }: { chat: Conversation }) {
  const tab = usePanelNotes();
  const channel = threadChannel(chat);
  const { rows, query, pages } = useChatPages(channel ? { channel_id: channel, include_archived: true } : {});
  const can = useCan();
  const mayOpen = useHas("messages.list") && can("messages.list");
  const open = (id: string) => {
    if (tab && !tab.kept && !tab.full) tab.toggle();
    openPanel("conversation", id);
  };
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  if (!rows) return <Waiting />;
  const listed = listedThreads(rows, chat);
  return (
    <>
      {listed.length ? (
        <List>
          {listed.map((row) => (
            <Row
              key={row.id}
              title={
                <bdi>
                  {cleanText(row.title) || (row.kind === "side" ? t("On the side") : t("Conversation"))}
                </bdi>
              }
              sub={
                row.state === "archived" ? t("Archived") : row.state === "paused" ? t("Paused") : undefined
              }
              meta={
                <>
                  {row.pinned && <Pin size={12} aria-label={t("Pinned")} />}
                  {row.unread > 0 && t("{n} unread", { n: row.unread })}
                </>
              }
              actions={<ChatAlertButton chat={row} />}
              showActions
              onOpen={mayOpen ? () => open(row.id) : undefined}
            />
          ))}
        </List>
      ) : !pages.hasNextPage ? (
        <Empty title={channel ? t("No discussions here") : t("No threads here")} />
      ) : null}
      <ChatPageMore pages={pages} />
    </>
  );
}
