import { useLayoutEffect, useRef, useState } from "react";
import { type Agent, type Conversation, EngineError, asError, useCall, useOp } from "@/engine";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { isMemberChat, useCheckingPrivateAccess } from "./member-memory";

type Props = {
  chat: Conversation;
  agents: Agent[];
  beside: boolean;
  close: () => void;
};

export function MemberThreads({ chat, agents, beside, close }: Props) {
  const [chosen, choose] = useState(agents.length === 1 ? agents[0]?.id : undefined);
  const agent = agents.find((a) => a.id === chosen);
  return (
    <Dialog
      open
      width="sm"
      title={agent ? t("My private chats with {name}", { name: agentName(agent) }) : t("My private chats")}
      about={agent ? t("Each chat has its own messages and memories.") : t("Choose an agent")}
      onOpenChange={(show) => !show && close()}
    >
      {agent ? (
        <ThreadList key={agent.id} chat={chat} agent={agent.id} beside={beside} close={close} />
      ) : (
        <div className="grid gap-2">
          {agents.map((a) => (
            <Button key={a.id} className="min-w-0 justify-start" onClick={() => choose(a.id)}>
              <bdi className="truncate">{agentName(a)}</bdi>
            </Button>
          ))}
        </div>
      )}
    </Dialog>
  );
}

function ThreadList({ chat, agent, beside, close }: Omit<Props, "agents"> & { agent: string }) {
  const call = useCall();
  const q = useOp(
    "conversations.member_threads",
    { id: agent },
    {
      topics: ["messages", "agents", "providers", "devices", "workspaces", "privacy"],
    },
  );
  const checking = useCheckingPrivateAccess(true, q);
  const [title, setTitle] = useState("");
  const request = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState<string>();
  const [error, setError] = useState<EngineError>();
  useLayoutEffect(() => () => request.current?.abort(), [call]);

  async function open(id?: string) {
    if (request.current || (!id && !title.trim())) return;
    const abort = new AbortController();
    request.current = abort;
    setBusy(id ?? "new");
    setError(undefined);
    try {
      const { id: target } = id
        ? { id }
        : await call(
            "conversations.start_member_thread",
            { agent_id: agent, title: title.trim() },
            abort.signal,
          );
      abort.signal.throwIfAborted();
      const live = await call("conversations.get", { id: target }, abort.signal);
      abort.signal.throwIfAborted();
      if (
        live.id !== target ||
        live.workspace_id !== chat.workspace_id ||
        !isMemberChat(live) ||
        live.state !== (q.data?.find((row) => row.id === id)?.state ?? "open") ||
        live.agent_ids.length !== 1 ||
        live.agent_ids[0] !== agent ||
        (live.agent_access != null && live.agent_access !== "chat" && live.agent_access !== "manage")
      )
        throw new EngineError({
          code: "not_found",
          message: t("This chat is unavailable here. Check the active workspace."),
        });
      close();
      if (live.id === chat.id) return;
      if (beside) openPanel("conversation", live.id);
      else go("/chat/" + live.id);
    } catch (e) {
      if (!abort.signal.aborted) setError(asError(e));
    } finally {
      request.current = null;
      if (!abort.signal.aborted) setBusy(undefined);
    }
  }

  if (checking) return <Waiting />;
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  if (!q.data) return <Waiting />;
  return (
    <div className="grid min-w-0 gap-4">
      <form
        className="grid gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void open();
        }}
      >
        <Field label={t("New private chat name")}>
          <Input maxLength={120} value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Button kind="primary" type="submit" disabled={!!busy || !title.trim()} busy={busy === "new"}>
          {t("Start private chat")}
        </Button>
      </form>
      {error && <ErrorNote error={error} />}
      {q.data.length > 0 && (
        <div className="grid min-w-0 gap-1">
          {q.data.map((row) => (
            <Button
              key={row.id}
              kind="ghost"
              className="min-w-0 justify-start"
              aria-current={row.id === chat.id ? "page" : undefined}
              disabled={!!busy}
              busy={busy === row.id}
              onClick={() => void open(row.id)}
            >
              <bdi className="truncate">{row.title || t("Private chat")}</bdi>
              {row.state === "paused" || row.state === "archived" ? (
                <span className="shrink-0 text-xs text-fg2">
                  {row.state === "paused" ? t("Paused") : t("Archived")}
                </span>
              ) : (
                (row.is_default || row.follow_up) && (
                  <span className="shrink-0 text-xs text-fg2">
                    {row.is_default ? t("Default") : t("Private follow-up")}
                  </span>
                )
              )}
            </Button>
          ))}
        </div>
      )}
    </div>
  );
}
