import { MessageSquare } from "lucide-react";
import { lazy, Suspense, useLayoutEffect, useRef, useState } from "react";
import type { Agent, Conversation } from "@/contracts";
import { asError, EngineError, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { draftStore, hasContents, needsOriginalWindow, useDraftKeys } from "@/features/chat/drafts";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Textarea, Waiting } from "@/kit";
import { useAgentAccess, useOwner } from "@/shell/role";
import { agentName } from "./names";
import { allowsTool } from "./tool-access";

const Chat = lazy(() =>
  import("@/features/chat/conversation").then(({ ConversationView }) => ({ default: ConversationView })),
);
const proposal = "agents.propose_profile";

function sameProfile(reviewed: Agent, current: Agent) {
  return (
    current.workspace_id === reviewed.workspace_id &&
    current.id === reviewed.id &&
    current.state === "active" &&
    !current.hidden &&
    !!reviewed.copy_revision &&
    current.copy_revision === reviewed.copy_revision &&
    current.portrait === reviewed.portrait
  );
}

function isProfileChat(chat: Conversation, agent: Agent) {
  return (
    chat.workspace_id === agent.workspace_id &&
    chat.kind === "direct" &&
    chat.state === "open" &&
    chat.origin === "owner" &&
    !chat.parent_id &&
    !chat.channel_id &&
    chat.agent_ids.length === 1 &&
    chat.agent_ids[0] === agent.id
  );
}

const changed = () =>
  new EngineError({
    code: "conflict",
    message: t("The agent or profile changed. Check its settings and try again."),
  });

export function ProfileRequest({ agent }: { agent: Agent }) {
  const ws = useWorkspace();
  const owner = useOwner();
  const access = useAgentAccess();
  const operations = useHasAll([
    "agents.get",
    proposal,
    "approvals.get",
    "approvals.answer",
    "conversations.create",
    "conversations.get",
    "messages.list",
    "messages.send",
  ]);
  const allowed =
    owner === true &&
    operations &&
    ws.state === "active" &&
    ws.id === agent.workspace_id &&
    agent.state === "active" &&
    !agent.hidden &&
    !!agent.copy_revision &&
    access([agent.id], "manage") &&
    access([agent.id], "chat") &&
    allowsTool(agent, proposal);
  const call = useCall();
  const draftKey = useDraftKeys();
  const button = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const request = useRef<AbortController>(undefined);
  const current = useRef<{ agent: Agent; call: typeof call }>(undefined);
  const [open, show] = useState(false);
  const [text, write] = useState("");
  const [chatId, setChat] = useState<string>();
  const [opening, wait] = useState(false);
  const [error, report] = useState<EngineError>();
  const title = t("Profile changes for {name}", { name: agentName(agent) });

  useLayoutEffect(() => {
    current.current = allowed ? { agent, call } : undefined;
    if (!allowed) request.current?.abort();
  }, [agent, allowed, call]);
  useLayoutEffect(
    () => () => {
      request.current?.abort();
      request.current = undefined;
    },
    [],
  );

  async function openDraft() {
    const words = text.trim();
    if (!words || !allowed || request.current) return;
    const attempt = new AbortController();
    request.current = attempt;
    wait(true);
    report(undefined);
    const check = () => {
      attempt.signal.throwIfAborted();
      if (current.current?.call !== call || !sameProfile(agent, current.current.agent)) throw changed();
    };
    try {
      const latest = await call("agents.get", { id: agent.id }, attempt.signal);
      check();
      if (!sameProfile(agent, latest)) throw changed();
      const chat = await call("conversations.create", { agent_ids: [agent.id], title }, attempt.signal);
      check();
      if (!isProfileChat(chat, agent)) throw changed();

      // This is a fresh chat. A draft found here belongs to the person who wrote it.
      const draft = draftStore(draftKey(chat.id));
      draft.refresh?.();
      const before = draft.get();
      if (
        hasContents(before) ||
        needsOriginalWindow(before) ||
        before.saved.length ||
        before.choice ||
        before.channelReceipt
      ) {
        throw new EngineError({
          code: "conflict",
          message: t("This chat already has a draft. Your request is still here."),
        });
      }
      const prompt = t(
        "Propose these profile changes for the agent with ID {id}. Ask me if anything is unclear.",
        {
          id: agent.id,
        },
      );
      draft.set({ ...before, team: [agent.id], text: prompt + "\n\n" + words });
      write("");
      setChat(chat.id);
    } catch (issue) {
      if (!attempt.signal.aborted) report(asError(issue));
    } finally {
      if (request.current === attempt) {
        request.current = undefined;
        wait(false);
      }
    }
  }

  const close = () => {
    request.current?.abort();
    request.current = undefined;
    wait(false);
    show(false);
  };
  if (!allowed) return null;
  return (
    <>
      <div>
        <Button ref={button} icon={MessageSquare} aria-haspopup="dialog" onClick={() => show(true)}>
          {t(chatId ? "Open profile chat" : "Ask for profile changes")}
        </Button>
      </div>
      {open && (
        <Dialog
          open
          onOpenChange={(visible) => !visible && close()}
          onOpenAutoFocus={(event) => {
            if (!input.current) return;
            event.preventDefault();
            input.current.focus();
          }}
          returnTo={button}
          title={title}
          about={t("Send your request in chat, then review the proposed changes before saving.")}
          width={chatId ? "lg" : "md"}
        >
          {chatId ? (
            <ProfileChat agent={agent} id={chatId} />
          ) : (
            <form
              className="space-y-3"
              onSubmit={(event) => {
                event.preventDefault();
                void openDraft();
              }}
            >
              <Field label={t("What would you like to change?")}>
                <Textarea
                  ref={input}
                  rows={4}
                  value={text}
                  onChange={(event) => write(event.target.value)}
                  readOnly={opening}
                />
              </Field>
              {error && <ErrorNote error={error} />}
              <div className="flex justify-end">
                <Button type="submit" kind="primary" busy={opening} disabled={!text.trim()}>
                  {t("Open chat draft")}
                </Button>
              </div>
            </form>
          )}
        </Dialog>
      )}
    </>
  );
}

function ProfileChat({ agent, id }: { agent: Agent; id: string }) {
  const chat = useOp("conversations.get", { id }, { topics: ["messages", "runs", "agents", "devices"] });
  if (chat.error) return <ErrorNote error={chat.error} onRetry={() => void chat.refetch()} />;
  if (chat.data && (chat.data.id !== id || !isProfileChat(chat.data, agent))) {
    return <ErrorNote error={changed()} />;
  }
  if (!chat.data) return <Waiting />;
  return (
    <div className="h-[min(55dvh,32rem)] min-h-0">
      <Suspense fallback={<Waiting />}>
        <Chat conversation={chat.data} beside />
      </Suspense>
    </div>
  );
}
