import type { Agent, Conversation, RoutineAction, RoutineLog } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { useCheckingPrivateAccess } from "@/features/chat/member-memory";
import { t } from "@/i18n";
import { useCan } from "@/shell/role";

// A routine may have been edited since the run, or the owner may have
// changed the ask at approval. Only the occurrence knows where it went.
export function reportChat(log: RoutineLog) {
  if (log.thread_id && log.chat_id) return;
  return log.thread_id || log.chat_id || undefined;
}

export function readableChat(chat: Conversation, id: string, workspace: string) {
  return (
    chat.id === id &&
    chat.workspace_id === workspace &&
    chat.agent_access !== "none" &&
    !chat.origin.startsWith("model-client:")
  );
}

export function useReportChat(id?: string | null) {
  const can = useCan();
  const workspace = useWorkspace();
  const enabled = !!id && can("conversations.get") && can("messages.list");
  const chat = useOp(
    "conversations.get",
    { id: id ?? "" },
    {
      enabled,
      topics: ["conversations", "devices", "workspaces", "agents"],
    },
  );
  const checking = useCheckingPrivateAccess(enabled, chat);
  return enabled && !checking && !chat.error && chat.data && readableChat(chat.data, id, workspace.id)
    ? chat.data
    : undefined;
}

// Like agents.ask, prefer an exact ID over a name and default to the
// workspace lead. A discussion projects its main chat's current roster.
function acceptsReport(chat: Conversation, requested: string | null | undefined, agents?: Agent[]) {
  if (chat.state === "archived" || chat.channel_state === "archived" || chat.agent_access === "view")
    return false;
  if (!requested && chat.kind !== "group") return true;
  const team = agents?.filter((a) => a.workspace_id === chat.workspace_id && a.state !== "archived");
  const who = requested?.trim().replace(/^@+/, "");
  const agent = requested
    ? (team?.find((a) => a.id === who) ?? team?.find((a) => a.name.toLowerCase() === who?.toLowerCase()))
    : team?.find((a) => a.lead);
  return !!agent && (chat.kind !== "group" || chat.agent_ids.includes(agent.id));
}

export function useReportDestination(action: RoutineAction) {
  const id = "prompt" in action ? action.conversation_id : null;
  const requested = "prompt" in action ? action.agent_id : null;
  const current = useReportChat(id);
  const can = useCan();
  const enabled = !!current && (!!requested || current.kind === "group") && can("agents.list");
  const agents = useOp("agents.list", {}, { enabled, topics: ["agents", "devices", "workspaces"] });
  const checking = useCheckingPrivateAccess(enabled, agents);
  const team = enabled && !checking && !agents.error ? agents.data : undefined;
  const chat = current && acceptsReport(current, requested, team) ? current : undefined;
  const label = !("prompt" in action)
    ? undefined
    : !id
      ? t("A separate conversation for each run")
      : chat
        ? chat.title || t("The conversation")
        : t("Conversation unavailable");
  return { id, label, ready: !id || !!chat };
}

export function useOccurrenceChat(log: RoutineLog) {
  const chat = useReportChat(reportChat(log));
  return !log.thread_id || (chat?.kind === "work" && chat.routine_run_id === log.run_id) ? chat : undefined;
}

type DestinationProps = { log: RoutineLog; showNote?: boolean };

export function RunDestination(props: DestinationProps) {
  const { log } = props;
  if (reportChat(log)) return <RecordedChat {...props} />;
  return log.agent_step && log.outcome === "done" ? <span>{t("Conversation unavailable")}</span> : null;
}

function RecordedChat({ log, showNote }: DestinationProps) {
  const chat = useOccurrenceChat(log);
  if (!chat) return <span>{t("Conversation unavailable")}</span>;
  return (
    <>
      <span className="block">
        {log.thread_id
          ? t("Separate routine conversation")
          : t("Chat · {name}", { name: chat.title || t("The conversation") })}
      </span>
      {showNote && log.note}
    </>
  );
}
