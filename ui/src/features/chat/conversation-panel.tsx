import { useOp } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Waiting } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { ConversationView } from "./conversation";
import { ConversationMenu } from "./menu";
import { AgentModel } from "./agent-model";

/** A conversation beside another screen: a side chat, or the thread behind a task. */
export default function ConversationPanel({ id }: PanelProps) {
  const q = useOp(
    "conversations.get",
    { id },
    { topics: ["messages", "runs", "agents", "devices", "workspaces"] },
  );
  const c = q.error ? undefined : q.data;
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
        <ConversationView key={id} conversation={c} beside />
      ) : q.error ? (
        <ErrorNote className="m-5" error={q.error} onRetry={() => void q.refetch()} />
      ) : (
        <Waiting className="px-5" />
      )}
    </Panel>
  );
}
