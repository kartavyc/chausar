import { useLayoutEffect, useRef, useState } from "react";
import { type Agent, type Conversation, EngineError, asError, useCall } from "@/engine";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { openPanel } from "@/shell/panel";
import { threadChannel } from "./thread-list";

export function canOpenPrivateFromRoom(chat: Conversation) {
  return (
    !!threadChannel(chat) &&
    !chat.origin.startsWith("model-client:") &&
    chat.state === "open" &&
    (!chat.channel_state || chat.channel_state === "open") &&
    (chat.agent_access == null || chat.agent_access === "chat" || chat.agent_access === "manage")
  );
}

export async function openRoomPrivateChat(
  call: ReturnType<typeof useCall>,
  chat: Conversation,
  agent: string,
  signal: AbortSignal,
) {
  const fresh = await call("conversations.get", { id: chat.id }, signal);
  signal.throwIfAborted();
  if (
    fresh.id !== chat.id ||
    fresh.channel_id !== chat.channel_id ||
    fresh.workspace_id !== chat.workspace_id ||
    !canOpenPrivateFromRoom(fresh) ||
    !chat.agent_ids.includes(agent) ||
    !fresh.agent_ids.includes(agent)
  )
    throw new EngineError({
      code: "conflict",
      message: t("The team changed elsewhere. Reopen to see the latest team."),
    });
  // Only the agent crosses over. The engine resolves the current reader and
  // checks their grant again, even when they already have a private chat.
  return call("conversations.open_member_chat", { id: agent }, signal);
}

export function PrivateRoomChat({
  chat,
  agents,
  close,
}: {
  chat: Conversation;
  agents: Agent[];
  close: () => void;
}) {
  const call = useCall();
  const request = useRef<AbortController | null>(null);
  const opened = useRef(false);
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState<EngineError>();
  useLayoutEffect(() => () => request.current?.abort(), [call]);

  async function open(agent: string) {
    if (request.current) return;
    const abort = new AbortController();
    request.current = abort;
    setBusy(agent);
    setError(undefined);
    try {
      const target = await openRoomPrivateChat(call, chat, agent, abort.signal);
      if (abort.signal.aborted) return;
      opened.current = true;
      close();
      openPanel("conversation", target.id);
    } catch (e) {
      if (!abort.signal.aborted) setError(asError(e));
    } finally {
      request.current = null;
      if (!abort.signal.aborted) setBusy(undefined);
    }
  }

  return (
    <Dialog
      open
      width="sm"
      title={t("Open private chat")}
      about={t(
        "Choose an agent to open or resume your private chat. Messages stay separate from the team chat.",
      )}
      onOpenChange={(show) => !show && close()}
      onCloseAutoFocus={(event) => {
        if (opened.current) event.preventDefault();
      }}
      actions={<Button onClick={close}>{t("Cancel")}</Button>}
    >
      <div className="grid gap-2">
        {agents.map((agent) => (
          <Button
            key={agent.id}
            className="min-w-0 justify-start"
            busy={busy === agent.id}
            disabled={!!busy}
            onClick={() => void open(agent.id)}
          >
            <bdi className="truncate">{agentName(agent)}</bdi>
          </Button>
        ))}
        {error && <ErrorNote error={error} />}
      </div>
    </Dialog>
  );
}
