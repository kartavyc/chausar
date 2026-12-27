import { X } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Agent, Choice, Conversation, SideExchange } from "@/contracts";
import { type EngineError, asError, useCall, useHas, useStatus, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, ErrorNote, IconButton, Select, Sheet, Textarea, prefs, useStore } from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { useNarrow } from "@/shell/layout";
import { useConversationAccess, useMay } from "@/shell/role";
import { useDraftKey } from "./drafts";

type Session = {
  scope: string;
  agent?: string;
  question: string;
  exchanges: SideExchange[];
  ai?: Choice;
  busy?: boolean;
  error?: EngineError;
};

export const sideNotice = () =>
  t("Chausar doesn’t save these questions or answers. The AI provider may keep them.");

// Both entry points use the same uncached call. Only the open sheet holds the
// exchange. Never put it in a route, shared draft, mutation cache or toast.
export function useSideQuestion(chat: Conversation | undefined, team: Agent[]) {
  const call = useCall();
  const may = useMay("conversations.side_question");
  const access = useConversationAccess(chat);
  const has = useHas("conversations.side_question");
  const asleep = useAsleep();
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const identity = useDraftKey(chat?.id ?? "");
  const choices = team.filter(
    (a) => a.workspace_id === ws.id && !a.hidden && a.state === "active" && chat?.agent_ids.includes(a.id),
  );
  const enabled =
    !!chat &&
    chat.workspace_id === ws.id &&
    ws.state === "active" &&
    !asleep &&
    online &&
    chat.state === "open" &&
    may &&
    access("chat") &&
    has &&
    choices.length > 0;
  const scope = JSON.stringify([
    identity,
    enabled,
    chat?.choice,
    choices.map((a) => [a.id, a.provider_id, a.model, a.effort]),
  ]);
  const [session, setSession] = useState<Session>();
  const pending = useRef<AbortController | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  if (session && session.scope !== scope) setSession(undefined);
  useLayoutEffect(() => {
    return () => {
      pending.current?.abort();
      pending.current = null;
    };
  }, [scope, call]);

  function close() {
    pending.current?.abort();
    pending.current = null;
    setSession(undefined);
    const back = opener.current;
    requestAnimationFrame(() => back?.isConnected && back.focus({ preventScroll: true }));
  }

  async function ask(s: Session) {
    const agent = choices.find((a) => a.id === s.agent);
    const question = s.question.trim();
    if (!enabled || !chat || !agent || s.scope !== scope || !question || s.busy || pending.current) return;
    const request = new AbortController();
    pending.current = request;
    setSession({ ...s, busy: true, error: undefined });
    const { provider_id, model, effort } = agent;
    try {
      const reply = await call(
        "conversations.side_question",
        {
          conversation_id: chat.id,
          agent_id: agent.id,
          expected_choice: chat.choice ?? { provider_id, model, effort },
          previous_ai: s.ai,
          question,
          earlier: s.exchanges,
        },
        request.signal,
      );
      if (!request.signal.aborted)
        setSession({
          scope,
          agent: agent.id,
          question: "",
          ai: reply.ai,
          exchanges: [...s.exchanges, { question, answer: reply.answer }].slice(-20),
        });
    } catch (e) {
      if (!request.signal.aborted) setSession({ ...s, error: asError(e) });
    } finally {
      if (pending.current === request) pending.current = null;
    }
  }

  function open(question = "", from?: HTMLElement | null) {
    if (!enabled || !chat || pending.current) return;
    opener.current =
      from ?? document.querySelector<HTMLElement>(`[data-conversation-menu="${CSS.escape(chat.id)}"]`);
    const first = {
      scope,
      agent: chat.agent_ids.length === 1 ? choices[0]?.id : undefined,
      question,
      exchanges: [],
    };
    setSession(first);
    // Only a direct user action can start a paid call. For groups, ask who should answer first.
    if (question && first.agent) void ask(first);
  }

  const pane = enabled && session?.scope === scope && (
    <Questions
      session={session}
      choices={choices}
      set={setSession}
      send={() => void ask(session)}
      close={close}
    />
  );
  return { enabled, open, pane };
}

function Questions({
  session: s,
  choices,
  set,
  send,
  close,
}: {
  session: Session;
  choices: Agent[];
  set: (s: Session) => void;
  send: () => void;
  close: () => void;
}) {
  const narrow = useNarrow() && window.__CHAUSAR__?.platform !== "desktop";
  const enterSends = useStore(prefs, (p) => p.enterSends) && !narrow;
  const agent = choices.find((a) => a.id === s.agent);
  const chosen = !!agent;
  const area = useRef<HTMLTextAreaElement>(null);
  const log = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
    if (!narrow && chosen && !s.busy) area.current?.focus();
  }, [s.busy, s.exchanges, chosen, narrow]);
  return (
    <Sheet open onOpenChange={(o) => !o && close()} title={t("Ask something on the side")}>
      <header className="space-y-2 border-b border-line p-4">
        <div className="flex items-center justify-between gap-2">
          <h2 className="font-semibold">{t("Ask something on the side")}</h2>
          <IconButton icon={X} label={t("Close panel")} onClick={close} />
        </div>
        <p className="text-sm text-fg2">
          {t("The AI can use recent messages, saved notes and current progress. It can’t use tools.")}
        </p>
        <p className="text-sm text-fg2">{sideNotice()}</p>
        {choices.length > 1 || !agent ? (
          <Select
            label={t("Choose an agent")}
            placeholder={t("Choose an agent")}
            value={s.agent}
            options={choices.map((a) => ({ value: a.id, label: agentName(a) }))}
            disabled={s.busy || !!s.exchanges.length}
            onChange={(agent) => set({ ...s, agent, error: undefined })}
          />
        ) : (
          <p className="truncate font-medium">{agentName(agent)}</p>
        )}
      </header>
      <div
        ref={log}
        role="log"
        aria-label={t("Side questions")}
        className="min-h-0 flex-1 space-y-4 overflow-auto p-4 whitespace-pre-wrap wrap-anywhere"
      >
        {s.exchanges.map((e, index) => (
          <div key={index} className="space-y-3">
            <article aria-label={t("You said")} className="ml-6 rounded-lg bg-inner px-3 py-2">
              {e.question}
            </article>
            <article aria-label={t("{name} said", { name: agentName(agent) })}>{e.answer}</article>
          </div>
        ))}
      </div>
      <div className="space-y-2 border-t border-line p-4">
        {s.error && <ErrorNote error={s.error} />}
        <Textarea
          ref={area}
          autoFocus={!narrow}
          aria-label={t("Side question")}
          placeholder={t("Side question")}
          autoComplete="off"
          spellCheck={false}
          maxRows={6}
          readOnly={s.busy}
          value={s.question}
          onChange={(e) => set({ ...s, question: e.currentTarget.value, error: undefined })}
          onKeyDown={(e) => {
            if (
              e.key === "Enter" &&
              !e.shiftKey &&
              !e.nativeEvent.isComposing &&
              (enterSends || e.ctrlKey || e.metaKey)
            ) {
              e.preventDefault();
              send();
            }
          }}
        />
        <div className="flex justify-end">
          <Button kind="primary" busy={s.busy} disabled={!agent || !s.question.trim()} onClick={send}>
            {t("Ask")}
          </Button>
        </div>
      </div>
    </Sheet>
  );
}
