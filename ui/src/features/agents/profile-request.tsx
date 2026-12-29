import { MessageSquare } from "lucide-react";
import { lazy, Suspense, useLayoutEffect, useRef, useState } from "react";
import type { Agent, Conversation } from "@/contracts";
import {
  type StoredFile,
  asError,
  EngineError,
  useCall,
  useCurrentServer,
  useHasAll,
  useOp,
  useWorkspace,
} from "@/engine";
import { AgentModel } from "@/features/chat/agent-model";
import { draftStore, hasContents, needsOriginalWindow, useDraftKeys } from "@/features/chat/drafts";
import { ProfilePortraitTarget } from "@/features/content/chat-asset-portrait";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Textarea, Waiting } from "@/kit";
import { useAgentAccess, useConversationAccess, useOwner } from "@/shell/role";
import { agentName } from "./names";
import { ProfilePortrait, type ProfilePortraits } from "./profile-portrait";
import { WorkspacePortrait, pictureProblem } from "./workspace-portrait";
import { allowsTool } from "./tool-access";

const Chat = lazy(() =>
  import("@/features/chat/conversation").then(({ ConversationView }) => ({ default: ConversationView })),
);
const proposal = "agents.propose_profile";

function canRequestProfile(agent: Agent) {
  return (
    agent.state === "active" &&
    !agent.hidden &&
    !!agent.copy_revision &&
    agent.management?.mode !== "off" &&
    allowsTool(agent, proposal)
  );
}

function sameAgent(a: Agent, b: Agent) {
  return a.workspace_id === b.workspace_id && a.id === b.id;
}

function sameProfile(a: Agent, b: Agent) {
  return (
    sameAgent(a, b) &&
    a.copy_revision === b.copy_revision &&
    a.portrait === b.portrait &&
    a.management?.revision === b.management?.revision &&
    a.required_ai?.provider_id === b.required_ai?.provider_id &&
    a.required_ai?.model === b.required_ai?.model &&
    a.required_ai?.effort === b.required_ai?.effort &&
    !!a.required_ai === !!b.required_ai &&
    a.next_ai?.provider_id === b.next_ai?.provider_id &&
    a.next_ai?.model === b.next_ai?.model &&
    a.next_ai?.effort === b.next_ai?.effort &&
    !!a.next_ai === !!b.next_ai
  );
}

function isProfileChat(chat: Conversation, agent: Agent) {
  return (
    chat.workspace_id === agent.workspace_id &&
    chat.kind === "direct" &&
    chat.state === "open" &&
    chat.origin === "owner" &&
    !chat.about &&
    !chat.routine_run_id &&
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

type ProfileReview = { displayed: Agent; saved: Agent; call: ReturnType<typeof useCall> };

export function ProfileRequest({ agent }: { agent: Agent }) {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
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
    !me.error &&
    me.data?.host_owner === true &&
    !me.data.device_id &&
    operations &&
    ws.state === "active" &&
    ws.id === agent.workspace_id &&
    agent.state === "active" &&
    !agent.hidden &&
    access([agent.id], "manage") &&
    access([agent.id], "chat");
  // A chat, local words and generated picture IDs belong to one owner on one server.
  if (!allowed) return null;
  return <Request key={JSON.stringify([server.id, server.url, ws.id, agent.id])} agent={agent} />;
}

function Request({ agent }: { agent: Agent }) {
  const call = useCall();
  const draftKey = useDraftKeys();
  const button = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const request = useRef<AbortController>(undefined);
  const current = useRef<{ agent: Agent; call: typeof call }>(undefined);
  const [open, show] = useState(false);
  const [review, setReview] = useState<ProfileReview>();
  const [text, write] = useState("");
  const [file, select] = useState<StoredFile>();
  const [chatId, setChat] = useState<string>();
  // A reviewed tool restriction may remove the ability to propose another edit.
  // Keep the existing chat open so the owner can see the result and finish the picture.
  const allowed = !!chatId || canRequestProfile(agent);
  const [portraits, setPortraits] = useState<string[]>([]);
  const [opening, wait] = useState(false);
  const [error, report] = useState<EngineError>();
  const title = t("Profile changes for {name}", { name: agentName(review?.saved ?? agent) });

  useLayoutEffect(() => {
    current.current = allowed ? { agent, call } : undefined;
    if (!allowed) request.current?.abort();
  }, [agent, allowed, call]);
  useLayoutEffect(
    () => () => {
      current.current = undefined;
      request.current?.abort();
      request.current = undefined;
    },
    [],
  );

  async function run(work: (signal: AbortSignal) => Promise<void>) {
    if (!allowed || request.current) return;
    const attempt = new AbortController();
    request.current = attempt;
    wait(true);
    report(undefined);
    try {
      await work(attempt.signal);
    } catch (issue) {
      if (!attempt.signal.aborted) report(asError(issue));
    } finally {
      if (request.current === attempt) {
        request.current = undefined;
        wait(false);
      }
    }
  }

  function check(signal: AbortSignal, { displayed, saved, call }: ProfileReview) {
    signal.throwIfAborted();
    const active = current.current;
    // The settings page may still show its old query result while its refresh catches up.
    if (active?.call !== call || (!sameProfile(active.agent, displayed) && !sameProfile(active.agent, saved)))
      throw changed();
  }

  function openRequest() {
    if (chatId) {
      show(true);
      return;
    }
    void run(async (signal) => {
      // Start the request with the saved profile before the owner writes anything.
      const saved = await call("agents.get", { id: agent.id }, signal);
      if (!sameAgent(agent, saved) || !canRequestProfile(saved)) throw changed();
      const starting = { displayed: agent, saved, call };
      check(signal, starting);
      setReview(starting);
      input.current?.focus();
      show(true);
    });
  }

  function openDraft() {
    const words = [file && t("Use the attached picture for this profile."), text.trim()]
      .filter(Boolean)
      .join("\n");
    if (!words || !review) return;
    const { saved } = review;
    void run(async (signal) => {
      check(signal, review);
      const latest = await call("agents.get", { id: saved.id }, signal);
      check(signal, review);
      if (!canRequestProfile(latest) || !sameProfile(saved, latest)) throw changed();
      if (file) {
        const current = await call("files.get", { id: file.id }, signal);
        check(signal, review);
        if (
          !allowsTool(latest, "files.read") ||
          current.workspace_id !== saved.workspace_id ||
          current.id !== file.id ||
          current.version !== file.version ||
          current.sha256 !== file.sha256 ||
          current.name !== file.name ||
          pictureProblem(current)
        )
          throw new EngineError({
            code: "conflict",
            message: t("The picture changed or is unavailable. Choose it again."),
          });
      }
      const chat = await call("conversations.create", { agent_ids: [saved.id], title }, signal);
      check(signal, review);
      if (!isProfileChat(chat, saved) || (chat.agent_access && chat.agent_access !== "manage"))
        throw changed();

      // The agent can change while the engine creates the conversation, before
      // the settings page receives the event. Check again before storing private words.
      const confirmed = await call("agents.get", { id: saved.id }, signal);
      check(signal, review);
      if (!canRequestProfile(confirmed) || !sameProfile(saved, confirmed)) throw changed();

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
          id: saved.id,
        },
      );
      draft.set({
        ...before,
        team: [saved.id],
        text: prompt + "\n\n" + words,
        files: file
          ? [
              {
                key: crypto.randomUUID(),
                name: file.name,
                size: file.size,
                mime: file.mime,
                file: { id: file.id, version: file.version, sha256: file.sha256 },
              },
            ]
          : [],
      });
      select(undefined);
      write("");
      setChat(chat.id);
    });
  }

  const close = () => {
    request.current?.abort();
    request.current = undefined;
    wait(false);
    report(undefined);
    setReview(undefined);
    show(false);
  };
  if (!allowed) return null;
  return (
    <>
      <div>
        <Button
          ref={button}
          icon={MessageSquare}
          aria-haspopup="dialog"
          onClick={openRequest}
          busy={!open && opening}
        >
          {t(chatId ? "Open profile chat" : "Ask for profile changes")}
        </Button>
        {!open && error && <ErrorNote error={error} />}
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
            <ProfileChat
              agent={agent}
              id={chatId}
              ids={portraits}
              onLeave={() => {
                close();
                setChat(undefined);
              }}
              onMade={(id) => {
                const active = current.current;
                if (active?.call === call && sameAgent(active.agent, agent))
                  setPortraits((ids) => (ids.includes(id) ? ids : [id, ...ids]));
              }}
            />
          ) : (
            <form
              className="space-y-3"
              onSubmit={(event) => {
                event.preventDefault();
                openDraft();
              }}
            >
              {(file || allowsTool(agent, "files.read")) && (
                <WorkspacePortrait file={file} select={select} disabled={opening} />
              )}
              <Field label={t("What would you like to change?")}>
                <Textarea
                  ref={input}
                  rows={4}
                  value={text}
                  onChange={(event) => write(event.target.value)}
                  readOnly={opening}
                />
              </Field>
              <p className="text-sm text-mute">
                {t("After saving, you can review extra access and your own notifications here.")}
              </p>
              {error && <ErrorNote error={error} />}
              <div className="flex flex-wrap justify-end gap-2">
                <Button type="submit" kind="primary" busy={opening} disabled={!text.trim() && !file}>
                  {t("Open chat draft")}
                </Button>
                {error?.code === "conflict" && (
                  <Button type="button" disabled={opening} onClick={openRequest}>
                    {t("Reload profile")}
                  </Button>
                )}
                <Button
                  type="button"
                  onClick={() => {
                    write("");
                    select(undefined);
                    close();
                  }}
                >
                  {t("Discard request")}
                </Button>
              </div>
            </form>
          )}
        </Dialog>
      )}
    </>
  );
}

function ProfileChat({
  agent,
  id,
  ids,
  onMade,
  onLeave,
}: { agent: Agent; id: string; onLeave: () => void } & ProfilePortraits) {
  const chat = useOp("conversations.get", { id }, { topics: ["messages", "runs", "agents", "devices"] });
  const access = useConversationAccess(chat.data);
  if (chat.error || (chat.data && (chat.data.id !== id || !isProfileChat(chat.data, agent)))) {
    return (
      <div className="space-y-2">
        <ErrorNote error={chat.error ?? changed()} onRetry={() => void chat.refetch()} />
        <Button onClick={onLeave}>{t("Leave this profile chat")}</Button>
      </div>
    );
  }
  if (!chat.data) return <Waiting />;
  const canReview = access("manage");
  return (
    <ProfilePortraitTarget value={canReview ? agent : null}>
      <div className="space-y-2">
        {canReview && (
          <div className="space-y-2">
            <p className="text-sm text-mute">
              {t("If you have a pending proposal, review it before changing the model or picture here.")}
            </p>
            <AgentModel chat={chat.data} />
            <ProfilePortrait agent={agent} ids={ids} onMade={onMade} />
          </div>
        )}
        <div className="h-[min(55dvh,32rem)] min-h-0">
          <Suspense fallback={<Waiting />}>
            <Chat conversation={chat.data} beside />
          </Suspense>
        </div>
      </div>
    </ProfilePortraitTarget>
  );
}
