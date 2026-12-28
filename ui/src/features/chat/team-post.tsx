import { MessageSquare, Users, X } from "lucide-react";
import { type Ref, useId, useImperativeHandle, useLayoutEffect, useRef, useState } from "react";
import type { Conversation, Message } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { Button, ErrorNote, IconButton, Segmented, prefs, useStore } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { useMay } from "@/shell/role";
import { Audience } from "./audience";
import { useDraftKey } from "./drafts";
import { focusList } from "./shortcuts";
import { textOf } from "./parts";
import { teamDraft, teamPostInput, teamReplyable } from "./team-post-draft";
import { TeamPostFiles, useTeamPostFiles } from "./team-post-files";

export { useHasTeamDraft } from "./team-post-draft";

export type TeamPostHandle = {
  replyTo: (message: Message) => void;
  add: (files: Iterable<File>) => void;
  drop: (path: string) => void;
};

export function useTeamPost(c: Conversation, area: string, asleep: boolean) {
  const ws = useWorkspace();
  const can = useMay("messages.post_to_team");
  const has = useHasAll(["messages.post_to_team", "people.audiences"]);
  const group = c.kind === "group" && ws.kind === "business" && c.workspace_id === ws.id;
  const eligible = has && can && group && c.origin !== "history_import";
  const key = useDraftKey(area);
  const source = teamDraft(key, c);
  const { team, draft, busy: teamBusy } = useStore(source);
  const people = useOp(
    "people.audiences",
    { for_post: true },
    { enabled: eligible, topics: ["devices", "workspaces"], every: 60000 },
  );
  const audience = !people.error ? people.data?.find((p) => p.workspace_id === ws.id) : undefined;
  const current = audience?.review?.readers.some((p) => p.role === "member");
  const active = group && team;
  const show = active || (eligible && (current || !!draft));
  const ready = eligible && !!current && c.state === "open" && !asleep;
  const [askBusy, setBusy] = useState(false);
  const busy = !!teamBusy || askBusy;
  const choice = show && (
    <div className="flex flex-wrap items-center gap-x-2 gap-y-1 pb-1.5">
      <Segmented
        label={t("How to send")}
        value={team ? "team" : "ask"}
        onChange={(v) => {
          if (!askBusy && !source.get().busy) {
            source.set((s) => ({ ...s, team: v === "team" }));
          }
        }}
        options={[
          {
            value: "ask",
            label: t("Ask an agent"),
            icon: <MessageSquare aria-hidden size={15} />,
            disabled: busy,
          },
          {
            value: "team",
            label: t("Team post"),
            icon: <Users aria-hidden size={15} />,
            disabled: busy || (!ready && !draft),
          },
        ]}
      />
      <Audience />
    </div>
  );
  return { key, active, choice, setBusy, source, ready, people, audience };
}

export function TeamPostComposer({
  mode,
  chat,
  onSent,
  onStop,
  stopping,
  ref,
}: {
  mode: ReturnType<typeof useTeamPost>;
  chat: Conversation;
  onSent: () => void;
  onStop?: () => void;
  stopping: boolean;
  ref?: Ref<TeamPostHandle>;
}) {
  const { source, ready, people } = mode;
  const { draft, files, busy } = useStore(source);
  const id = useId();
  const area = useRef<HTMLTextAreaElement>(null);
  const narrow = useNarrow();
  const enter = useStore(prefs, (p) => p.enterSends) && !narrow;
  const send = useAction("messages.post_to_team", { quiet: true });
  const { byId } = useAgents();
  const readers = mode.audience?.review?.readers ?? [];
  const access = mode.audience?.review?.revision ?? "";
  const agents = chat.agent_ids.toSorted();
  const pending = mode.audience?.pending_invite;
  const mayRead = useMay("messages.get");
  const replyId = draft?.reply_to;
  const original = useOp(
    "messages.get",
    { id: replyId ?? "" },
    {
      enabled: !!replyId && mayRead,
      topics: ["messages"],
    },
  );
  function matchesReply(message?: Message) {
    return (
      !!message &&
      message.id === replyId &&
      message.workspace_id === chat.workspace_id &&
      message.conversation_id === chat.id &&
      message.updated_at === draft?.expected_reply_updated_at &&
      teamReplyable(message)
    );
  }
  const reply = mayRead && !original.error && matchesReply(original.data) ? original.data : undefined;
  const preview =
    reply &&
    (textOf(reply.parts).trim() ||
      reply.parts
        .flatMap((p) =>
          p.type === "team_post"
            ? (p.attachments ?? []).map((f) => f.name)
            : p.type === "file"
              ? [p.name]
              : [],
        )
        .join(" · ") ||
      t("Message"));

  const text = draft?.text ?? "";
  const changed =
    !!draft &&
    (JSON.stringify(draft.expected_agents) !== JSON.stringify(agents) || draft.expected_access !== access);
  function revise(
    current: ReturnType<typeof source.get>,
    next: { text?: string; replyId?: string | null; replyUpdatedAt?: number; review?: boolean },
  ) {
    const previous = current.draft;
    const words = next.text ?? previous?.text ?? "";
    const reply_to = next.replyId === undefined ? previous?.reply_to : next.replyId;
    return {
      ...current,
      draft:
        words || reply_to || current.files.length
          ? {
              conversation_id: chat.id,
              text: words,
              request_id: crypto.randomUUID(),
              expected_agents: (!next.review && previous?.expected_agents) || agents,
              expected_access: !next.review && previous ? previous.expected_access : access,
              ...(reply_to
                ? {
                    reply_to,
                    expected_reply_updated_at: next.replyUpdatedAt ?? previous?.expected_reply_updated_at,
                  }
                : {}),
            }
          : undefined,
    };
  }
  function edit(next: Parameters<typeof revise>[1]) {
    if (!source.get().team || source.get().busy) return;
    send.reset();
    source.set((current) => revise(current, next));
  }
  const attachments = useTeamPostFiles({
    source,
    enabled: ready,
    change(update) {
      const current = source.get();
      const files = update(current.files);
      if (files.length === current.files.length && files.every((f, i) => f === current.files[i])) return;
      send.reset();
      source.set(revise({ ...current, files }, {}));
    },
    async checkAudience() {
      if (changed) return false;
      const result = await people.refetch();
      const fresh = result.data?.find((w) => w.workspace_id === chat.workspace_id)?.review;
      return (
        !!area.current?.isConnected &&
        !result.error &&
        !!fresh?.readers.some((p) => p.role === "member") &&
        fresh.revision === source.get().draft?.expected_access
      );
    },
  });
  const blocked =
    !ready ||
    changed ||
    !(text.trim() || files.length) ||
    text.length > 4000 ||
    !!busy ||
    files.some((f) => !f.pin) ||
    (!!files.length && !attachments.allowed) ||
    (!!replyId && !reply);

  useImperativeHandle(ref, () => ({
    replyTo(message) {
      if (
        !ready ||
        source.get().busy ||
        !source.get().team ||
        message.workspace_id !== chat.workspace_id ||
        message.conversation_id !== chat.id ||
        !teamReplyable(message)
      )
        return;
      edit({ replyId: message.id, replyUpdatedAt: message.updated_at });
      area.current?.focus();
    },
    add: attachments.add,
    drop: attachments.drop,
  }));
  useLayoutEffect(() => {
    const el = area.current;
    if (el) {
      el.style.height = "auto";
      el.style.height = Math.min(192, el.scrollHeight) + "px";
    }
  }, [text]);
  async function post() {
    const current = source.get();
    if (blocked || !draft || !current.team || current.busy || current.draft !== draft) return;
    const input = teamPostInput(draft, files);
    if (!input) return;
    source.set({ ...current, busy: "post" });
    try {
      if (replyId) {
        const fresh = await original.refetch();
        if (fresh.error || !matchesReply(fresh.data) || !area.current?.isConnected) return;
      }
      await send.mutateAsync(input);
      if (source.get().draft?.request_id === input.request_id) source.set({ team: true, files: [] });
      if (area.current?.isConnected) onSent();
    } catch {
      void people.refetch();
      if (replyId) void original.refetch();
    } finally {
      if (source.get().busy === "post") source.set((s) => ({ ...s, busy: undefined }));
    }
  }
  function discard() {
    if (!source.get().team || source.get().busy) return;
    send.reset();
    source.set({ team: true, files: [] });
    area.current?.focus();
  }
  return (
    <div
      data-team-composer=""
      className="min-w-0 rounded-xl border border-field/60 bg-surface shadow-[0_3px_14px_var(--line-soft)] focus-within:border-accent-strong"
    >
      {replyId && (
        <div className="flex min-w-0 items-center gap-2 border-b border-line py-1 pl-3.5 pr-1 text-sm text-fg2">
          <div className="min-w-0 flex-1 wrap-anywhere" aria-live="polite">
            {reply ? (
              <>
                <p>{t("Replying to")}</p>
                <p dir="auto" className="line-clamp-2">
                  {preview}
                </p>
              </>
            ) : original.isFetching ? (
              t("Checking the original message")
            ) : (
              t(
                "The original message changed or is unavailable. Remove the reply or select the message again.",
              )
            )}
          </div>
          <IconButton
            size="sm"
            icon={X}
            label={t("Do not reply to this")}
            disabled={!!busy}
            onClick={() => {
              edit({ replyId: null });
              area.current?.focus();
            }}
          />
        </div>
      )}
      <TeamPostFiles actions={attachments} files={files} editable={ready} canUpload={!changed} busy={busy} />
      <textarea
        ref={area}
        data-message=""
        data-draft-busy={busy ? "" : undefined}
        readOnly={!!busy}
        rows={1}
        value={text}
        aria-describedby={id}
        aria-label={t("Write a team post")}
        placeholder={t("Write a team post")}
        onChange={(e) => edit({ text: e.currentTarget.value })}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return;
          if (e.key === "Enter" && !e.shiftKey && (enter || e.ctrlKey || e.metaKey)) {
            e.preventDefault();
            if (!e.repeat) void post();
          } else if (e.key === "Escape" && replyId && !busy) {
            e.preventDefault();
            edit({ replyId: null });
          } else if (e.key === "Escape" && area.current?.closest("[data-chat-main]") && focusList()) {
            e.preventDefault();
          }
        }}
        className="block w-full resize-none bg-transparent px-3.5 pb-1 pt-3 text-read outline-none"
      />
      <div className="space-y-1 px-3 py-2">
        {!ready && (
          <p role="status" className="text-sm text-fg2">
            {t("Posting needs an open chat and a current workspace team.")}
          </p>
        )}
        {ready && changed && (
          <section
            aria-label={t("Who can read this chat?")}
            className="mt-1 space-y-1 rounded-lg bg-inner px-3 py-2 text-sm"
          >
            <p role="status" className="font-medium">
              {t("The team changed. Check access before posting.")}
            </p>
            <div className="max-h-24 overflow-auto text-fg2 wrap-anywhere">
              <p>{tn(readers.length, "Owners and 1 device", "Owners and {n} devices")}</p>
              <p>
                {readers
                  .map(
                    (p) =>
                      (p.name || t("Teammate {id}", { id: p.device_id.slice(-6) })) +
                      " (" +
                      (p.role === "viewer" ? t("Viewer") : t("Member")) +
                      ")",
                  )
                  .join(" · ")}
              </p>
              <p>
                {t("Agents")} ·{" "}
                {chat.agent_ids
                  .map((id) => byId.get(id))
                  .map((a) => (a ? agentName(a) : t("Unavailable")))
                  .join(" · ")}
              </p>
              {pending && <p>{t("An unused invitation can give another device access.")}</p>}
            </div>
            <Button size="sm" disabled={!!busy} onClick={() => edit({ review: true })}>
              {t("Use current team")}
            </Button>
          </section>
        )}
        {text.length > 3600 && (
          <p className="text-xs text-fg2" role="status">
            {text.length} / 4,000
          </p>
        )}
        {send.error && <ErrorNote error={send.error} />}
        <div className="flex flex-wrap items-center justify-end gap-2">
          <p id={id} className="min-w-0 basis-full text-xs text-fg2">
            {t("People with access to this chat can read your post. Even @names won’t start an agent.")}
          </p>
          {onStop && (
            <Button size="sm" busy={stopping} onClick={onStop}>
              {t("Stop")}
            </Button>
          )}
          {draft && (
            <Button kind="ghost" size="sm" disabled={!!busy} onClick={discard}>
              {t("Clear team draft")}
            </Button>
          )}
          <Button kind="primary" disabled={blocked} busy={busy === "post"} onClick={() => void post()}>
            {t("Post to team")}
          </Button>
        </div>
      </div>
    </div>
  );
}
