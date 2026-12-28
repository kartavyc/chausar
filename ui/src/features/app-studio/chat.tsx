/**
 * Each project's own conversation, built on Chausar's conversations, messages and runs, with the
 * same AI picker as any other chat.
 */
import { MessagesSquare, Send, Sparkles, Square } from "lucide-react";
import { useState } from "react";
import type { Message, Part } from "@/contracts";
import { type Conversation, useAction, useOp } from "@/engine";
import { ChatModel } from "@/features/chat/chat-model";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, Field, Load, Status, Textarea, Time, Waiting, toast } from "@/kit";
import { useMay } from "@/shell/role";
import { isProjectChat } from "./projects";

function messageText(m: Message): string {
  const lines: string[] = [];
  for (const part of m.parts as Part[]) {
    if (part.type === "text" && "text" in part && typeof part.text === "string") {
      lines.push(part.text);
    } else if (part.type === "note" && "text" in part && typeof part.text === "string") {
      lines.push(part.text);
    } else if (part.type === "error" && "error" in part && part.error && typeof part.error === "object") {
      const msg = (part.error as { message?: string }).message;
      if (msg) lines.push(msg);
    }
  }
  return lines.join("\n").trim();
}

function senderLabel(m: Message): string {
  if (m.sender.kind === "owner") return t("You");
  if (m.sender.kind === "agent") return t("Agent");
  if (m.sender.kind === "chausar") return t("Chausar");
  return t("Participant");
}

type PanelProps = {
  projectName: string;
  generating: boolean;
  hasUnsavedChanges: boolean;
  /** Keep the project files as they are before the agent can change them. */
  onBeforeSend?: () => Promise<void>;
  onGenerate?: (request: string) => Promise<boolean>;
};

/** Shows a chat only after the engine confirms it is this project's own. */
export function ProjectChat({
  conversationId,
  slug,
  onStartNew,
  ...panel
}: PanelProps & { conversationId: string; slug: string; onStartNew?: () => Promise<void> }) {
  const conv = useOp("conversations.get", { id: conversationId }, { topics: ["conversations", "runs"] });
  const [starting, setStarting] = useState(false);

  if (!conv.error && conv.data && isProjectChat(conv.data, slug)) {
    return <ProjectChatPanel chat={conv.data} {...panel} />;
  }
  if ((!conv.error && conv.data) || conv.error?.code === "not_found") {
    return (
      <Empty
        icon={MessagesSquare}
        title={t("This project's chat is not available")}
        action={
          onStartNew && (
            <Button
              busy={starting}
              onClick={() => {
                setStarting(true);
                void onStartNew().finally(() => setStarting(false));
              }}
            >
              {t("Start a new project chat")}
            </Button>
          )
        }
      >
        {onStartNew
          ? t(
              "It may be archived, removed or belong to something else. Restore it in Chat or start a new one.",
            )
          : t("Ask the workspace owner to open this project and check its chat.")}
      </Empty>
    );
  }
  if (conv.error) return <ErrorNote error={conv.error} onRetry={() => void conv.refetch()} />;
  return <Waiting rows={3} />;
}

function ProjectChatPanel({
  chat,
  projectName,
  generating,
  hasUnsavedChanges,
  onBeforeSend,
  onGenerate,
}: PanelProps & { chat: Conversation }) {
  const conversationId = chat.id;
  const maySend = useMay("messages.send");

  const msgs = useOp(
    "messages.list",
    { conversation_id: conversationId, limit: 50 },
    { topics: ["messages", "conversations", "runs"] },
  );
  const openRuns = useOp(
    "runs.list",
    { conversation_id: conversationId, open: true, limit: 5 },
    { topics: ["runs"] },
  );
  const providers = useOp("providers.list", {}, { topics: ["providers"] });
  const agents = useOp("agents.list", {}, { topics: ["agents"] });

  const [draft, setDraft] = useState("");
  const [preparing, setPreparing] = useState(false);
  const send = useAction("messages.send", {
    onSuccess: () => {
      setDraft("");
      void msgs.refetch();
      void openRuns.refetch();
    },
  });
  const stopRun = useAction("runs.stop", {
    onSuccess: () => {
      toast(t("Stopped the reply"));
      void openRuns.refetch();
    },
  });
  const hasConnectedProvider = (providers.data ?? []).some((p) => p.connected);
  const activeRun = openRuns.data?.[0];
  const team = chat.agent_ids.flatMap((id) => agents.data?.find((agent) => agent.id === id) ?? []);

  const handleSend = async () => {
    const text = draft.trim();
    if (!text || preparing || send.isPending || generating) return;
    setPreparing(true);
    try {
      await onBeforeSend?.();
      await send.mutateAsync({ conversation_id: conversationId, text }).catch(() => undefined);
    } finally {
      setPreparing(false);
    }
  };

  async function handleGenerate() {
    const text = draft.trim();
    if (!text || !onGenerate || generating || hasUnsavedChanges || activeRun) return;
    if (await onGenerate(text)) setDraft("");
  }

  return (
    <div className="flex h-full min-h-0 flex-col gap-3 p-4">
      <div className="flex flex-wrap items-end justify-between gap-2 border-b border-line pb-3">
        <div className="min-w-0">
          <h2 className="text-sm font-semibold">{t("Project conversation")}</h2>
          <p className="text-xs text-fg2">
            {t("Messages here stay with {name} and separate from other app projects.", { name: projectName })}
          </p>
        </div>
        {/* The same picker as any chat, so a saved choice stays visible when its AI is away. */}
        {agents.data && <ChatModel conversation={chat} team={team} disabled={generating} />}
      </div>

      {activeRun && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line bg-surface px-3 py-2 text-sm">
          <Status tone="working">{t("Reply in progress")}</Status>
          <Button
            size="sm"
            icon={Square}
            busy={stopRun.isPending}
            onClick={() => stopRun.mutate({ id: activeRun.id })}
          >
            {t("Stop")}
          </Button>
        </div>
      )}

      {!hasConnectedProvider && providers.data && (
        <p className="rounded-md border border-line bg-inner px-3 py-2 text-sm text-fg2">
          {t(
            "No AI provider is connected yet. You can still build, edit, preview and test this app locally.",
          )}
        </p>
      )}

      <div className="flex min-h-48 flex-1 flex-col gap-2 overflow-y-auto">
        <Load
          query={msgs}
          empty={
            <Empty icon={MessagesSquare} title={t("No project messages yet")}>
              {t("Ask for layout ideas or keep design notes for this project here.")}
            </Empty>
          }
        >
          {(list) => {
            const ordered = [...list].sort((a, b) => a.seq - b.seq);
            return (
              <ul className="flex flex-col gap-2" aria-label={t("Project messages")}>
                {ordered.map((m) => {
                  const body = messageText(m);
                  return (
                    <li key={m.id} className="rounded-md border border-line bg-surface px-3 py-2.5 text-sm">
                      <div className="mb-1 flex items-center justify-between gap-2 text-xs text-fg2">
                        <span className="font-medium text-fg">{senderLabel(m)}</span>
                        <Time at={m.created_at} />
                      </div>
                      <p className="whitespace-pre-wrap text-fg">{body || t("(No text)")}</p>
                    </li>
                  );
                })}
              </ul>
            );
          }}
        </Load>
      </div>

      {maySend && (
        <form
          className="flex flex-col gap-2 border-t border-line pt-3"
          onSubmit={(e) => {
            e.preventDefault();
            void handleSend();
          }}
        >
          <Field label={t("Message for this project")}>
            <Textarea
              value={draft}
              disabled={generating}
              maxRows={4}
              placeholder={t("Ask about this app or note the next change")}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                  e.preventDefault();
                  void handleSend();
                }
              }}
            />
          </Field>
          {onGenerate && (
            <p className="text-xs text-fg2">
              {t("Apply with AI sends the current app blueprint and your request to the project model.")}
            </p>
          )}
          <div className="flex flex-wrap justify-end gap-2">
            {onGenerate && (
              <Button
                type="button"
                icon={Sparkles}
                busy={generating}
                why={hasUnsavedChanges ? t("Save your edits before applying a change with AI.") : undefined}
                disabled={!draft.trim() || !hasConnectedProvider || Boolean(activeRun) || preparing}
                onClick={() => void handleGenerate()}
              >
                {t("Apply with AI")}
              </Button>
            )}
            <Button type="submit" icon={Send} busy={preparing} disabled={!draft.trim() || generating}>
              {t("Send")}
            </Button>
          </div>
        </form>
      )}
    </div>
  );
}
