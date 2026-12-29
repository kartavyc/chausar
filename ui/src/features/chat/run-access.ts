import type { Conversation, Run } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { useAgentAccess, useConversationAccess, useMay } from "@/shell/role";

type Target = Pick<Run, "id" | "agent_id" | "conversation_id" | "state" | "turn">;

function currentAttempt(chat: Conversation, target: Target) {
  return (
    chat.id === target.conversation_id &&
    chat.active.some(
      (active) =>
        active.id === target.id &&
        active.agent_id === target.agent_id &&
        active.turn === target.turn &&
        active.state === target.state,
    )
  );
}

// A member may read this assignment but lack chat access to the agent or
// to an earlier participant. Keep inspection available in that case.
export function useRunChat(target: Target) {
  const workspace = useWorkspace().id;
  const mayRead = useMay("conversations.get");
  const result = useOp(
    "conversations.get",
    { id: target.conversation_id },
    {
      enabled: mayRead,
      topics: ["agents", "devices", "workspaces", "runs"],
    },
  );
  const chat =
    mayRead &&
    !result.error &&
    result.data?.workspace_id === workspace &&
    result.data.id === target.conversation_id
      ? result.data
      : undefined;
  const access = useConversationAccess(chat);
  const agent = useAgentAccess();
  const writable = access("chat") && agent([target.agent_id], "chat");
  return { chat, writable, current: !!chat && writable && currentAttempt(chat, target) };
}
