import { useOp } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Waiting } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { usePlace } from "@/shell/router";
import { ConversationView } from "./conversation";
import { ConversationMenu } from "./menu";
import { AgentModel } from "./agent-model";
import { ProviderHelpThread } from "./provider-help";
import { usePanelChat } from "./side-panel-chat";
import { isProviderReplyThread } from "./provider-help-source";

/** A conversation beside another screen: a side chat, or the thread behind a task. */
export default function ConversationPanel({ id }: PanelProps) {
  const q = useOp(
    "conversations.get",
    { id },
    { topics: ["messages", "runs", "agents", "devices", "workspaces"] },
  );
  const c = q.error ? undefined : q.data;
  const room = usePanelChat();
  const canRead = useMay("conversations.get");
  const checkRoom = !!room && room !== id && canRead;
  const anchor = useOp(
    "conversations.get",
    { id: room ?? "" },
    { enabled: checkRoom, topics: ["agents", "devices", "workspaces"] },
  );
  const related = c && anchor.data && !anchor.error && isProviderReplyThread(anchor.data, c);
  const helperThread = related ? c.id : checkRoom && anchor.isPending ? null : undefined;
  const [source, reply] = usePlace().query.get("side-message")?.split(":") ?? [];

  return (
    <Panel
      flush
      tabTitle={!q.error && c ? c.title || t("Conversation") : null}
      title={c?.title || (c?.kind === "side" ? t("On the side") : t("Conversation"))}
      openAs={`/chat/${id}`}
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
      ) : q.error ? (
        <ErrorNote className="m-5" error={q.error} onRetry={() => void q.refetch()} />
      ) : (
        <Waiting className="px-5" />
      )}
    </Panel>
  );
}
