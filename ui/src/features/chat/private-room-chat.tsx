import { LockKeyhole } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import {
  type Agent,
  type Conversation,
  EngineError,
  type Message,
  asError,
  useCall,
  useHasAll,
  useOp,
  useWorkspace,
} from "@/engine";
import { agentName } from "@/features/agents/names";
import { useWho } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { openPanel } from "@/shell/panel";
import { useCan, useConversationAccess, useMay, useRole } from "@/shell/role";
import { Link, go, usePlace } from "@/shell/router";
import { isMemberChat, memberMemoryOps, memberThreadOps, useCheckingPrivateAccess } from "./member-memory";
import { usePanelChat } from "./side-panel-chat";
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

/** Whether this reader may be offered their own private chat from here. The engine decides again. */
export function useMayOpenPrivate(chat: Conversation) {
  const supported = useHasAll(["conversations.open_member_chat", ...memberMemoryOps]);
  const member = useRole() === "member";
  const asleep = useAsleep();
  const ws = useWorkspace();
  const can = useCan();
  const chats = useConversationAccess(chat)("chat");
  return (
    supported &&
    member &&
    !asleep &&
    chats &&
    chat.workspace_id === ws.id &&
    ws.state === "active" &&
    chat.state === "open" &&
    !chat.parent_id &&
    (!chat.origin?.startsWith("model-client:") || isMemberChat(chat)) &&
    can("conversations.open_member_chat") &&
    can("conversations.get") &&
    can("messages.list") &&
    can("messages.send") &&
    memberMemoryOps.every(can)
  );
}

/** A reply is followed up with the agent that wrote it. Anyone else's message leaves the choice open. */
export function followUpAgents(message: Message, available: Agent[]) {
  const { sender } = message;
  if (
    message.state !== "complete" ||
    sender.kind === "chausar" ||
    message.parts.some(
      ({ type }) => type === "imported_turn" || type === "automated_update" || type === "context_reset",
    )
  )
    return [];
  return sender.kind === "agent" ? available.filter((agent) => agent.id === sender.agent_id) : available;
}

export async function openRoomPrivateChat(
  call: ReturnType<typeof useCall>,
  chat: Conversation,
  agent: string,
  signal: AbortSignal,
  message?: Message,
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
  if (message) {
    const source = await call("messages.get", { id: message.id }, signal);
    signal.throwIfAborted();
    if (
      source.id !== message.id ||
      source.updated_at !== message.updated_at ||
      source.workspace_id !== chat.workspace_id ||
      source.conversation_id !== chat.id ||
      !followUpAgents(source, [{ id: agent } as Agent]).length
    )
      throw new EngineError({ code: "conflict", message: t("Could not reach that message.") });
    return call(
      "conversations.start_member_thread",
      {
        agent_id: agent,
        title: t("Private follow-up {n}", { n: message.seq }),
        source: { room_id: chat.id, message_id: message.id, expected_updated_at: message.updated_at },
      },
      signal,
    );
  }
  return call("conversations.open_member_chat", { id: agent }, signal);
}

const followUpKey = "follow-up";

/** Keep old panel and full-screen links working. The saved anchor takes priority. */
export function followUpPlace(search: string, room: string, chat: string, message: string) {
  const query = new URLSearchParams(search);
  // A second return to the same message must scroll to it again.
  query.delete("message");
  query.set("panel", "conversation:" + chat);
  query.set(followUpKey, [chat, room, message].join(":"));
  return `/chat/${room}?${query}`;
}

export function followUpSource(query: URLSearchParams, chat: string) {
  const [target, room, message, ...rest] = query.get(followUpKey)?.split(":") ?? [];
  return target === chat && room && message && !rest.length ? { room, message } : undefined;
}

/** The private chat at full size, still knowing its way back. */
export function followUpFull(query: URLSearchParams, chat: string) {
  const saved = followUpSource(query, chat) && query.get(followUpKey);
  return `/chat/${chat}` + (saved ? "?" + new URLSearchParams({ [followUpKey]: saved }) : "");
}

export function PrivateRoomChat({
  chat,
  agents,
  source,
  opener,
  close,
}: {
  chat: Conversation;
  agents: Agent[];
  /** The message being followed up, when it was started from one. */
  source?: Message;
  opener?: HTMLElement | null;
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
      const target = await openRoomPrivateChat(call, chat, agent, abort.signal, source);
      if (abort.signal.aborted) return;
      opened.current = true;
      close();
      if (source) go(followUpPlace(window.location.search, chat.id, target.id, source.id));
      else openPanel("conversation", target.id);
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
      title={source ? t("Follow up privately") : t("Open private chat")}
      about={
        source
          ? t(
              "Choose an agent to open or resume your private chat. The message and the team chat are not copied there, and nothing is sent until you send it.",
            )
          : t(
              "Choose an agent to open or resume your private chat. Messages stay separate from the team chat.",
            )
      }
      returnTo={opener ? { current: opener } : undefined}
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

/** Private follow-ups offered on the messages of the team chat in the main view. */
export function usePrivateFollowUp(chat: Conversation) {
  const may = useMayOpenPrivate(chat);
  const reads = useMay("messages.get");
  const supported = useHasAll(memberThreadOps);
  const can = useCan();
  const { byId, self } = useWho();
  const ws = useWorkspace();
  const main = usePanelChat();
  const available = chat.agent_ids
    .flatMap((id) => byId.get(id) ?? [])
    .filter((a) => a.workspace_id === chat.workspace_id && !a.hidden && a.state === "active");
  const enabled =
    may &&
    reads &&
    supported &&
    memberThreadOps.every(can) &&
    main === chat.id &&
    canOpenPrivateFromRoom(chat);
  const [source, choose] = useState<{ message: Message; opener: HTMLElement | null; scope: string }>();
  const scope = JSON.stringify([ws.id, self, chat.id, available.map((a) => a.id)]);
  const agents = source ? followUpAgents(source.message, available) : [];
  // An open choice ends with the access, team or reader it was offered to.
  if (source && (!enabled || source.scope !== scope || !agents.length)) choose(undefined);
  return {
    open: (message: Message) =>
      enabled && message.conversation_id === chat.id && followUpAgents(message, available).length > 0
        ? (opener: HTMLElement | null) => choose({ message, opener, scope })
        : undefined,
    dialog: enabled && source?.scope === scope && agents.length > 0 && (
      <PrivateRoomChat
        key={source.message.id}
        chat={chat}
        agents={agents}
        source={source.message}
        opener={source.opener}
        close={() => choose(undefined)}
      />
    ),
  };
}

/** The way back to the team message, for as long as this reader can still open that team chat. */
export function FollowUpSource({ chat }: { chat: Conversation }) {
  const legacy = followUpSource(usePlace().query, chat.id);
  const may = useMay("conversations.get");
  const supported = useHasAll(memberThreadOps);
  const access = useMay("conversations.member_thread_source");
  const reads = useMay("messages.get");
  const allowed = may && reads && isMemberChat(chat);
  const link = useOp(
    "conversations.member_thread_source",
    { id: chat.id },
    {
      enabled: allowed && supported && access,
      topics: ["messages", "agents", "providers", "devices", "workspaces", "privacy"],
    },
  );
  const checking = useCheckingPrivateAccess(allowed && supported && access, link);
  const saved = !checking && supported && access && !link.error ? link.data : undefined;
  const from =
    saved?.follow_up && saved.room_id && saved.message_id
      ? { room: saved.room_id, message: saved.message_id }
      : !supported || saved?.is_default
        ? legacy
        : undefined;
  const enabled = !!from && allowed;
  const q = useOp(
    "conversations.get",
    { id: from?.room ?? "" },
    { enabled, topics: ["conversations", "agents", "devices", "workspaces"] },
  );
  const original = useOp(
    "messages.get",
    { id: from?.message ?? "" },
    {
      enabled: enabled && !saved?.follow_up,
      topics: ["conversations", "agents", "devices", "workspaces"],
    },
  );
  const room = enabled && !q.error ? q.data : undefined;
  if (allowed && saved?.follow_up && !from)
    return (
      <p className="px-4 py-2 text-xs text-fg2">
        {t("The original message changed or is no longer available.")}
      </p>
    );
  if (
    !from ||
    room?.id !== from.room ||
    room.workspace_id !== chat.workspace_id ||
    !canOpenPrivateFromRoom(room) ||
    (!saved?.follow_up &&
      (original.error ||
        original.data?.id !== from.message ||
        original.data.conversation_id !== room.id ||
        original.data.state !== "complete"))
  )
    return null;
  return (
    <div className="flex shrink-0 flex-wrap items-center justify-between gap-x-3 gap-y-1 border-b border-line px-4 py-2 text-xs text-fg2">
      <p className="flex items-center gap-1.5">
        <LockKeyhole size={14} aria-hidden />
        {t("Private follow-up · The team chat is not copied here")}
      </p>
      <Link
        className="text-accent hover:underline"
        to={`/chat/${room.id}?message=${encodeURIComponent(from.message)}`}
      >
        {t("Go to the original message")}
      </Link>
    </div>
  );
}
