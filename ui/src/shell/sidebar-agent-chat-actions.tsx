import { useQueryClient } from "@tanstack/react-query";
import { Mail, MailOpen, MessageSquarePlus } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { Agent, Conversation } from "@/contracts";
import { asError, EngineError, useCall, useHasAll, useWorkspace } from "@/engine";
import { readCountsChanged } from "@/engine/read-counts";
import { agentName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, toast, toastError, type MenuItem } from "@/kit";
import { agentConversations } from "./agent-folders";
import { ui } from "./layout";
import { openPanel } from "./panel";
import { match, usePlace, type Place } from "./router";
import { useAgentAccess, useCan } from "./role";

const pageSize = 100;
type Call = ReturnType<typeof useCall>;

async function agentChats(call: Call, workspace: string, agent: string, signal: AbortSignal) {
  const chats: Conversation[] = [];
  let last: Conversation | undefined;
  do {
    const page: Conversation[] = await call(
      "conversations.list",
      {
        agent_id: agent,
        limit: pageSize,
        history: { before: last && { id: last.id, last_at: last.last_at, pinned: last.pinned } },
      },
      signal,
    );
    chats.push(...page);
    last = page.length === pageSize ? page.at(-1) : undefined;
  } while (last && !signal.aborted);
  return agentConversations(chats, workspace, agent);
}

async function latestReply(call: Call, chat: Conversation, agent: string, signal: AbortSignal) {
  let before: string | undefined;
  do {
    const page = await call("messages.list", { conversation_id: chat.id, before, limit: pageSize }, signal);
    const reply = page.find(
      (m) =>
        m.workspace_id === chat.workspace_id &&
        m.conversation_id === chat.id &&
        m.created_at <= chat.last_at &&
        m.sender.kind === "agent" &&
        m.sender.agent_id === agent &&
        m.state !== "writing",
    );
    if (reply) return reply;
    before = page.length === pageSize ? page.at(-1)?.id : undefined;
  } while (before && !signal.aborted);
}

export function useSidebarAgentChatActions({
  agents,
  canStartChat,
  asleep,
}: {
  agents: Agent[];
  canStartChat: (agent: Agent) => boolean;
  asleep: boolean;
}) {
  const workspace = useWorkspace().id;
  const place = usePlace();
  const call = useCall();
  const client = useQueryClient();
  const access = useAgentAccess();
  const can = useCan();
  const markOps = ["conversations.list", "conversations.get", "conversations.read", "messages.list"] as const;
  const sideOps = ["agents.get", "conversations.list", "conversations.get", "conversations.create"] as const;
  const mayMark = useHasAll(markOps) && markOps.every(can);
  const mayCreateSide = useHasAll(sideOps) && sideOps.every(can) && !asleep;
  const canSide = (a: Agent) => mayCreateSide && a.state === "active" && canStartChat(a);
  const controller = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [side, setSide] = useState<{
    agent: string;
    parent: Conversation;
    place: Place;
    returnTo: RefObject<HTMLElement | null>;
  }>();
  const [name, rename] = useState("");
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const form = useId();
  useLayoutEffect(
    () => () => {
      controller.current?.abort();
    },
    [call, place],
  );

  async function run(work: (signal: AbortSignal) => Promise<void>, inline = false) {
    if (controller.current) return;
    const next = new AbortController();
    controller.current = next;
    setBusy(true);
    try {
      await work(next.signal);
    } catch (err) {
      if (!next.signal.aborted) {
        if (inline) setError(asError(err));
        else toastError(asError(err));
      }
    } finally {
      controller.current = null;
      setBusy(false);
    }
  }

  async function mark(agent: Agent, signal: AbortSignal) {
    const unread = agent.unread === 0;
    let matched = false;
    try {
      const chats = await agentChats(call, workspace, agent.id, signal);
      if (unread && chats.some((chat) => chat.unread_from_agent === agent.id)) return;
      for (const chat of chats) {
        if (signal.aborted) return;
        if (unread ? chat.unread > 0 : chat.unread_from_agent !== agent.id) continue;
        const reply = await latestReply(call, chat, agent.id, signal);
        if (!reply || signal.aborted) continue;
        const current = await call("conversations.get", { id: chat.id }, signal);
        if (
          signal.aborted ||
          current.workspace_id !== workspace ||
          current.id !== chat.id ||
          current.state === "archived" ||
          !current.agent_ids.includes(agent.id)
        )
          continue;
        if (unread && (current.unread !== 0 || current.last_at !== chat.last_at)) {
          toast(t("The latest reply changed. Check the chat again."));
          return;
        }
        await call(
          "conversations.read",
          { id: chat.id, message_id: reply.id, unread, advance_only: !unread },
          signal,
        );
        matched = true;
        if (unread) return;
      }
      if (!matched && !signal.aborted) toast(t("No matching messages"));
    } finally {
      readCountsChanged(client, workspace);
    }
  }

  const validParent = (c: Conversation, agent: string) =>
    c.workspace_id === workspace &&
    c.state === "open" &&
    (c.kind === "direct" || c.kind === "group") &&
    !c.parent_id &&
    !c.channel_id &&
    c.agent_ids.includes(agent) &&
    c.agent_access !== "view" &&
    c.agent_access !== "none" &&
    access(c.agent_ids, "chat");

  async function prepareSide(agent: Agent, returnTo: RefObject<HTMLElement | null>, signal: AbortSignal) {
    const chats = await agentChats(call, workspace, agent.id, signal);
    if (signal.aborted) return;
    const id = match("/chat/:id", place.path)?.id;
    const here = chats.find((c) => c.id === id);
    const main = here?.kind === "side" ? chats.find((c) => c.id === here.parent_id) : here;
    const parent =
      main && validParent(main, agent.id)
        ? main
        : chats.find((c) => c.kind === "direct" && validParent(c, agent.id));
    if (!parent) {
      toast({ title: t("New side chat"), about: t("Start a chat with {name}", { name: agentName(agent) }) });
      return;
    }
    rename("");
    setError(undefined);
    setSide({ agent: agent.id, parent, place, returnTo });
  }

  const agent = agents.find((a) => a.id === side?.agent);
  const sideAllowed = !!(
    side &&
    side.place === place &&
    agent &&
    canSide(agent) &&
    validParent(side.parent, agent.id)
  );
  useLayoutEffect(() => {
    if (sideAllowed) return () => controller.current?.abort();
  }, [sideAllowed]);
  if (side && !sideAllowed) setSide(undefined);

  const dialog = sideAllowed && side && agent && (
    <Dialog
      open
      title={t("New side chat")}
      width="sm"
      returnTo={side.returnTo}
      onOpenChange={(open) => !open && !busy && setSide(undefined)}
      actions={
        <>
          <Button disabled={busy} onClick={() => setSide(undefined)}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" type="submit" form={form} disabled={!name.trim()} busy={busy}>
            {t("Open side chat")}
          </Button>
        </>
      }
    >
      <form
        id={form}
        className="grid gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          const title = name.trim();
          if (!title) return;
          setError(undefined);
          void run(async (signal) => {
            const [parent, currentAgent] = await Promise.all([
              call("conversations.get", { id: side.parent.id }, signal),
              call("agents.get", { id: agent.id }, signal),
            ]);
            if (signal.aborted) return;
            if (
              parent.id !== side.parent.id ||
              !validParent(parent, agent.id) ||
              currentAgent.id !== agent.id ||
              currentAgent.workspace_id !== workspace ||
              currentAgent.hidden ||
              !canSide(currentAgent)
            ) {
              throw new EngineError({
                code: "conflict",
                message: t("This chat is unavailable here. Check the active workspace."),
              });
            }
            const created = await call(
              "conversations.create",
              { kind: "side", parent_id: parent.id, agent_ids: [agent.id], title },
              signal,
            );
            if (signal.aborted) return;
            setSide(undefined);
            ui.set((v) => ({ ...v, nav: false }));
            openPanel("conversation", created.id);
          }, true);
        }}
      >
        <p className="text-sm text-fg2">
          {t("Main chat")}{" "}
          <bdi className="font-medium text-fg">{cleanText(side.parent.title) || t("Conversation")}</bdi>
        </p>
        <Field label={t("Name")}>
          <Input autoFocus maxLength={120} value={name} onChange={(e) => rename(e.target.value)} />
        </Field>
        {error && <ErrorNote error={error} />}
      </form>
    </Dialog>
  );

  return {
    dialog,
    items: (agent: Agent, ref: RefObject<HTMLElement | null>): MenuItem[] => [
      mayMark &&
        access([agent.id], "view") && {
          label: agent.unread > 0 ? t("Mark as read") : t("Mark as unread"),
          icon: agent.unread > 0 ? MailOpen : Mail,
          disabled: busy,
          onSelect: () => void run((signal) => mark(agent, signal)),
        },
      canSide(agent) && {
        label: t("New side chat"),
        icon: MessageSquarePlus,
        disabled: busy,
        onSelect: () => void run((signal) => prepareSide(agent, ref, signal)),
      },
    ],
  };
}
