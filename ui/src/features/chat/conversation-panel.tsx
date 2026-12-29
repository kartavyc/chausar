import { useOp, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Empty, ErrorNote, Waiting } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useConversationAccess, useMay, useRole } from "@/shell/role";
import { usePlace } from "@/shell/router";
import { ConversationView } from "./conversation";
import { isMemberChat, useCheckingPrivateAccess } from "./member-memory";
import { ConversationMenu } from "./menu";
import { AgentModel } from "./agent-model";
import { ProviderHelpThread } from "./provider-help";
import { followUpFull } from "./private-room-chat";
import { usePanelChat } from "./side-panel-chat";
import { isProviderReplyThread } from "./provider-help-source";

/** A conversation beside another screen: a side chat, or the thread behind a task. */
export default function ConversationPanel({ id }: PanelProps) {
  const q = useOp(
    "conversations.get",
    { id },
    { topics: ["messages", "runs", "agents", "devices", "workspaces", "providers"] },
  );
  const role = useRole();
  const access = useConversationAccess(q.data);
  const { byId } = useAgents();
  const checking = useCheckingPrivateAccess(isMemberChat(q.data), q);
  const hidden = isMemberChat(q.data) && (role !== "member" || !access("chat"));
  const ws = useWorkspace();
  const c =
    !checking && !q.error && !hidden && q.data?.id === id && q.data.workspace_id === ws.id
      ? q.data
      : undefined;
  const title =
    c && isMemberChat(c)
      ? t("Private chat with {name}", { name: agentName(byId.get(c.agent_ids[0] ?? "")) })
      : cleanText(c?.title) || (c?.kind === "side" ? t("On the side") : t("Conversation"));
  const room = usePanelChat();
  const canRead = useMay("conversations.get");
  const checkRoom = !!room && room !== id && canRead;
  const anchor = useOp(
    "conversations.get",
    { id: room ?? "" },
    { enabled: checkRoom, topics: ["agents", "devices", "workspaces"] },
  );
  const related =
    c && checkRoom && !anchor.error && anchor.data?.id === room && isProviderReplyThread(anchor.data, c);
  const helperThread = related ? c.id : checkRoom && anchor.isPending ? null : undefined;
  const { query } = usePlace();
  const [source, reply] = query.get("side-message")?.split(":") ?? [];

  return (
    <Panel
      flush
      tabTitle={c ? title : null}
      title={
        c && isMemberChat(c) && cleanText(c.title) && c.title !== byId.get(c.agent_ids[0] ?? "")?.name
          ? cleanText(c.title) + " · " + title
          : title
      }
      openAs={c ? followUpFull(query, id) : undefined}
      actions={
        c && (
          <>
            <AgentModel chat={c} />
            <ConversationMenu conversation={c} />
          </>
        )
      }
    >
      {c ? (
        <ProviderHelpThread value={helperThread}>
          <ConversationView key={id} conversation={c} beside goTo={source === id ? reply : undefined} />
        </ProviderHelpThread>
      ) : checking ? (
        <Waiting className="px-5" />
      ) : q.error ? (
        <ErrorNote className="m-5" error={q.error} onRetry={() => void q.refetch()} />
      ) : (hidden && role) || (q.data && !hidden) ? (
        <Empty title={t("This chat is unavailable here. Check the active workspace.")} />
      ) : (
        <Waiting className="px-5" />
      )}
    </Panel>
  );
}
