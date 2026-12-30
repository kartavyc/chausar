import type { Run, Wait } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { recentMessages } from "@/features/chat/live";
import { DecisionChat } from "@/features/chat/decision-chat";
import { Question } from "@/features/chat/message-question";
import { questionScope } from "@/features/chat/question-draft";
import { useRunChat } from "@/features/chat/run-access";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";

// The wait title is shortened and has neither options nor an answer. Only
// answer the original question. Older requests remain reachable in chat.
export function HeldQuestion({ run, wait }: { run: Run; wait: Wait }) {
  const can = useCan();
  const me = useOp("people.me", {});
  const reader = me.data?.device_id ?? me.data?.role;
  const { chat, current } = useRunChat(run);
  const read =
    can("messages.list") &&
    can("conversations.get") &&
    !me.error &&
    !!reader &&
    chat?.workspace_id === run.workspace_id &&
    chat.state === "open" &&
    (!chat.channel_state || chat.channel_state === "open") &&
    chat.origin !== "history_import";
  const source = recentMessages(run.conversation_id);
  const page = useOp("messages.list", source, { enabled: read });
  const mayAnswer = useHas("messages.get") && can("messages.get") && can("messages.answer");
  const id = wait.key.slice("question:".length);
  const message =
    read && !page.error
      ? page.data?.find(
          (m) =>
            m.workspace_id === run.workspace_id &&
            m.conversation_id === run.conversation_id &&
            m.run_id === run.id &&
            m.sender.kind === "agent" &&
            m.sender.agent_id === run.agent_id &&
            m.parts.some((p) => p.type === "question" && p.id === id),
        )
      : undefined;
  const part = message?.parts.find((p) => p.type === "question" && p.id === id);
  const to =
    "/chat/" +
    encodeURIComponent(run.conversation_id) +
    (message ? "?message=" + encodeURIComponent(message.id) : "");
  return (
    <div className="min-w-0">
      {message && reader && part?.type === "question" ? (
        <DecisionChat value={chat}>
          <Question
            part={part}
            message={message}
            reactionScope={current && mayAnswer ? questionScope(reader, message) : undefined}
            fromHome
          />
        </DecisionChat>
      ) : (
        <h3 className="mb-2 font-medium wrap-anywhere">{wait.title}</h3>
      )}
      {can("conversations.get") && can("messages.list") && (
        <Button asChild kind={message ? "ghost" : "primary"}>
          <Link to={to}>{t("See the conversation")}</Link>
        </Button>
      )}
    </div>
  );
}
