import { MessageSquare, Users } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import type { Conversation, TeamPost } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { Button, ErrorNote, Segmented, prefs, store, useStore } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { useMay } from "@/shell/role";
import { Audience } from "./audience";
import { useDraftKey } from "./drafts";
import { focusList } from "./shortcuts";

type State = { team: boolean; draft?: TeamPost };

// A team draft belongs to this tab, chat, server and writer. A change in
// another window must never silently change what the Enter key will do.
function openDraft(key: string, chat: string) {
  let initial: State = { team: false };
  try {
    const saved = JSON.parse(sessionStorage.getItem(key) ?? "null");
    const d = saved?.draft;
    if (typeof saved?.team === "boolean") initial.team = saved.team;
    if (
      d?.conversation_id === chat &&
      typeof d.text === "string" &&
      typeof d.request_id === "string" &&
      Array.isArray(d.expected_agents) &&
      typeof d.expected_access === "string"
    ) {
      initial.draft = d;
    }
  } catch {
    // A private window can still keep the draft while this chat is open.
  }
  const source = store<State>(null, initial);
  source.subscribe(() => {
    try {
      const s = source.get();
      if (s.team || s.draft) sessionStorage.setItem(key, JSON.stringify(s));
      else sessionStorage.removeItem(key);
    } catch {
      // Keep editing in memory.
    }
  });
  return source;
}

const drafts = new Map<string, ReturnType<typeof openDraft>>();
const empty = store<State>(null, { team: false });
function draftOf(key: string, c: Conversation) {
  if (c.kind !== "group") return empty;
  if (!drafts.has(key)) drafts.set(key, openDraft("chausar.team-post." + key, c.id));
  return drafts.get(key)!;
}

export function useHasTeamDraft(key: string, c: Conversation) {
  return useStore(draftOf(key, c), (s) => !!s.draft);
}

export function useTeamPost(c: Conversation, area: string, asleep: boolean) {
  const ws = useWorkspace();
  const can = useMay("messages.post_to_team");
  const has = useHasAll(["messages.post_to_team", "people.audiences"]);
  const eligible = has && can && c.kind === "group" && ws.kind === "business" && c.workspace_id === ws.id;
  const key = useDraftKey(area);
  const source = draftOf(key, c);
  const { team, draft } = useStore(source);
  const people = useOp(
    "people.audiences",
    { for_post: true },
    { enabled: eligible, topics: ["devices", "workspaces"], every: 60000 },
  );
  const audience = !people.error ? people.data?.find((p) => p.workspace_id === ws.id) : undefined;
  const current = audience?.review?.readers.some((p) => p.role === "member");
  const show = eligible && (current || team || !!draft);
  const active = !!show && team;
  const ready = !!current && c.state === "open" && !asleep;
  const [busy, setBusy] = useState(false);
  const choice = show && (
    <div className="flex flex-wrap items-center gap-x-2 gap-y-1 pb-1.5">
      <Segmented
        label={t("How to send")}
        value={team ? "team" : "ask"}
        onChange={(v) => {
          if (!busy) source.set({ team: v === "team", draft });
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
  return { key, active, choice, setBusy, draft, source, ready, people, audience };
}

export function TeamPostComposer({
  mode,
  chat,
  onSent,
  onStop,
  stopping,
}: {
  mode: ReturnType<typeof useTeamPost>;
  chat: Conversation;
  onSent: () => void;
  onStop?: () => void;
  stopping: boolean;
}) {
  const { source, draft, ready, people, setBusy } = mode;
  const id = useId();
  const area = useRef<HTMLTextAreaElement>(null);
  const narrow = useNarrow();
  const enter = useStore(prefs, (p) => p.enterSends) && !narrow;
  const send = useAction("messages.post_to_team", {
    quiet: true,
    onSuccess: (_, sent) => {
      if (source.get().draft?.request_id === sent.request_id) source.set({ team: true });
    },
  });
  const { byId } = useAgents();
  const readers = mode.audience?.review?.readers ?? [];
  const access = mode.audience?.review?.revision ?? "";
  const agents = chat.agent_ids.toSorted();
  const pending = mode.audience?.pending_invite;

  const text = draft?.text ?? "";
  const changed =
    !!draft &&
    (JSON.stringify(draft.expected_agents) !== JSON.stringify(agents) || draft.expected_access !== access);
  const blocked = !ready || changed || !text.trim() || text.length > 4000 || send.isPending;
  function edit(text: string, reviewed = false) {
    send.reset();
    const previous = reviewed ? undefined : draft;
    source.set({
      team: true,
      draft: !text
        ? undefined
        : {
            conversation_id: chat.id,
            text,
            request_id: crypto.randomUUID(),
            expected_agents: previous?.expected_agents ?? agents,
            expected_access: previous?.expected_access ?? access,
          },
    });
  }
  useLayoutEffect(() => {
    setBusy(send.isPending);
    return () => setBusy(false);
  }, [setBusy, send.isPending]);
  useLayoutEffect(() => {
    const el = area.current;
    if (el) {
      el.style.height = "auto";
      el.style.height = Math.min(192, el.scrollHeight) + "px";
    }
  }, [text]);
  function post() {
    if (blocked || !draft) return;
    send.mutate(draft, { onSuccess: onSent, onError: () => void people.refetch() });
  }
  return (
    <div className="rounded-xl border border-field/60 bg-surface shadow-[0_3px_14px_var(--line-soft)] focus-within:border-accent-strong">
      <textarea
        ref={area}
        data-message=""
        data-draft-busy={send.isPending ? "" : undefined}
        readOnly={send.isPending}
        rows={1}
        value={text}
        aria-describedby={id}
        aria-label={t("Write a team post")}
        placeholder={t("Write a team post")}
        onChange={(e) => edit(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return;
          if (e.key === "Enter" && !e.shiftKey && (enter || e.ctrlKey || e.metaKey)) {
            e.preventDefault();
            if (!e.repeat) post();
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
            <Button size="sm" onClick={() => edit(text, true)}>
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
          <p id={id} className="min-w-36 flex-1 text-xs text-fg2">
            {t("People and agents with access can read this. Even @names won’t start an agent.")}
          </p>
          {onStop && (
            <Button size="sm" busy={stopping} onClick={onStop}>
              {t("Stop")}
            </Button>
          )}
          <Button kind="primary" disabled={blocked} busy={send.isPending} onClick={post}>
            {t("Post to team")}
          </Button>
        </div>
      </div>
    </div>
  );
}
