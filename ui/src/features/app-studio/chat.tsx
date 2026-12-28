/**
 * Dedicated per-project conversation and AI model picker built directly on Chausar's existing
 * conversations, messages, runs and providers operations. Keeps each project's chat separate.
 */
import { MessagesSquare, Send, Sparkles, Square } from "lucide-react";
import { useMemo, useState } from "react";
import type { Choice, Message, Part, Provider } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, Field, Load, Select, Status, Textarea, Time, toast, toastError } from "@/kit";
import { useMay } from "@/shell/role";

const DEFAULT_MODEL_VALUE = "__default__";

type ModelOption = {
  value: string;
  label: string;
  choice: Choice | null;
};

function buildModelOptions(providers: Provider[]): ModelOption[] {
  const options: ModelOption[] = [
    { value: DEFAULT_MODEL_VALUE, label: t("Workspace default"), choice: null },
  ];
  for (const p of providers) {
    if (!p.connected) continue;
    if (p.models.length === 0) {
      options.push({
        value: `${p.id}::`,
        label: p.name,
        choice: { provider_id: p.id, model: null, effort: null },
      });
      continue;
    }
    for (const m of p.models) {
      options.push({
        value: `${p.id}::${m.id}`,
        label: `${p.name} · ${m.name || m.id}`,
        choice: { provider_id: p.id, model: m.id, effort: null },
      });
    }
  }
  return options;
}

function encodeChoice(choice?: Choice | null): string {
  if (!choice?.provider_id) return DEFAULT_MODEL_VALUE;
  return `${choice.provider_id}::${choice.model ?? ""}`;
}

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

export function ProjectChatPanel({
  conversationId,
  projectName,
  generating,
  hasUnsavedChanges,
  onBeforeSend,
  onGenerate,
}: {
  conversationId: string;
  projectName: string;
  generating: boolean;
  hasUnsavedChanges: boolean;
  /** Keep the project files as they are before the agent can change them. */
  onBeforeSend?: () => Promise<void>;
  onGenerate?: (request: string) => Promise<boolean>;
}) {
  const maySend = useMay("messages.send");
  const mayChooseAi = useMay("conversations.choose_ai");

  const conv = useOp("conversations.get", { id: conversationId }, { topics: ["conversations", "runs"] });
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
  const chooseAi = useAction("conversations.choose_ai", {
    onSuccess: () => {
      toast(t("Updated project model"));
      void conv.refetch();
    },
  });

  const modelOptions = useMemo(() => buildModelOptions(providers.data ?? []), [providers.data]);
  const currentModelValue = encodeChoice(conv.data?.choice);
  const hasConnectedProvider = (providers.data ?? []).some((p) => p.connected);
  const activeRun = openRuns.data?.[0];

  const handleModelChange = (value: string) => {
    const picked = modelOptions.find((o) => o.value === value);
    if (!picked) return;
    chooseAi.mutate(
      {
        id: conversationId,
        choice: picked.choice,
        previous: conv.data?.choice ?? null,
      },
      { onError: (e) => toastError(e) },
    );
  };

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
        {mayChooseAi && modelOptions.length > 1 && (
          <div className="min-w-44 max-w-full">
            <Field label={t("Project model")}>
              <Select
                value={
                  modelOptions.some((o) => o.value === currentModelValue)
                    ? currentModelValue
                    : DEFAULT_MODEL_VALUE
                }
                onChange={handleModelChange}
                disabled={chooseAi.isPending || generating}
                options={modelOptions.map((o) => ({ value: o.value, label: o.label }))}
              />
            </Field>
          </div>
        )}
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
