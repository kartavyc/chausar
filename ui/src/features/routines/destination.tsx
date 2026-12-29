import type { RoutineAction, RoutineLog } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { useCan } from "@/shell/role";

// Earlier engines only returned the dedicated thread. Never substitute the
// current routine's destination for an occurrence that has no evidence.
export function reportChat(log: RoutineLog) {
  return "chat_id" in log && typeof log.chat_id === "string" ? log.chat_id : undefined;
}

function useChat(id?: string | null) {
  const can = useCan();
  const enabled = !!id && can("conversations.get");
  const chat = useOp("conversations.get", { id: id ?? "" }, { enabled, topics: ["conversations"] });
  return enabled && !chat.error && chat.data?.id === id ? chat.data : undefined;
}

export function useReportDestination(action: RoutineAction) {
  const id = "prompt" in action ? action.conversation_id : null;
  const chat = useChat(id);
  const label = !("prompt" in action)
    ? undefined
    : !id
      ? t("A separate conversation for each run")
      : chat
        ? chat.title || t("The conversation")
        : t("Conversation unavailable");
  return { id, label, ready: !id || !!chat };
}

export function RunDestination({ log }: { log: RoutineLog }) {
  const id = reportChat(log);
  if (log.thread_id) return <span>{t("Separate routine conversation")}</span>;
  return id ? <ExistingChat id={id} /> : null;
}

function ExistingChat({ id }: { id: string }) {
  const chat = useChat(id);
  return (
    <span>
      {chat ? t("Chat · {name}", { name: chat.title || t("The conversation") }) : t("Existing chat")}
    </span>
  );
}
