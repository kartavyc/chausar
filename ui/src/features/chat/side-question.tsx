import { use, useEffect, useLayoutEffect, useRef } from "react";
import type { Agent, Choice, Conversation, SideExchange } from "@/contracts";
import { type EngineError, asError, useCall, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, ErrorNote, Select, Textarea, Waiting, prefs, useStore } from "@/kit";
import { store, type Store } from "@/kit/store";
import { useAgents } from "@/features/agents/use-agents";
import { useOpenTemporaryPane } from "@/shell/panel-scope";
import { PanelTools } from "@/shell/panel-tabs";
import { useAsleep } from "@/shell/asleep";
import { useNarrow } from "@/shell/layout";
import { useConversationAccess, useMay } from "@/shell/role";
import { useDraftKey } from "./drafts";

type Session = {
  agent?: string;
  question: string;
  exchanges: SideExchange[];
  ai?: Choice;
  busy?: boolean;
  error?: EngineError;
};

export const sideNotice = () =>
  t("Chausar doesn’t save these questions or answers. The AI provider may keep them.");

// Both entry points use the same uncached call. The live tab owns the
// exchange and can release it without writing its contents to an address or cache.
function useQuestionAccess(chat: Conversation | undefined, team: Agent[]) {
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
  return { enabled, choices, scope };
}

type QuestionState = { session: Session; scope: string; submit: boolean };

export function useSideQuestion(chat: Conversation | undefined, team: Agent[]) {
  const { enabled, choices, scope } = useQuestionAccess(chat, team);
  const openPanel = useOpenTemporaryPane();

  function open(question = "", from?: HTMLElement | null) {
    if (!enabled || !chat || !openPanel) return;
    const agent = chat.agent_ids.length === 1 ? choices[0]?.id : undefined;
    const data = store<QuestionState>(null, {
      session: { agent, question, exchanges: [] },
      scope,
      submit: !!question && !!agent,
    });
    openPanel(chat.id, {
      title: t("Ask something on the side"),
      opener:
        from ?? document.querySelector<HTMLElement>(`[data-conversation-menu="${CSS.escape(chat.id)}"]`),
      content: <QuestionPane id={chat.id} data={data} />,
    });
  }

  return { enabled: enabled && !!openPanel, open };
}

function QuestionPane({ id, data }: { id: string; data: Store<QuestionState> }) {
  const query = useOp(
    "conversations.get",
    { id },
    { topics: ["messages", "agents", "devices", "workspaces"] },
  );
  const chat = query.error ? undefined : query.data;
  const { byId, query: agents } = useAgents();
  const team = chat?.agent_ids.flatMap((agent) => byId.get(agent) ?? []) ?? [];
  const { enabled, choices, scope } = useQuestionAccess(chat, team);
  const state = useStore(data);
  const session = state.session;
  const call = useCall();
  const pending = useRef<AbortController | null>(null);
  const visible = use(PanelTools)?.visible ?? true;
  const loading = query.isPending || agents.isPending;
  const valid = enabled && !agents.error && state.scope === scope;
  useLayoutEffect(() => {
    if (!loading && !valid && state.scope !== "")
      data.set({ session: { question: "", exchanges: [] }, scope: "", submit: false });
  }, [data, loading, valid, state.scope]);
  useLayoutEffect(() => {
    return () => {
      const request = pending.current;
      if (!request) return;
      request.abort();
      pending.current = null;
      data.set((old) => ({ ...old, session: { ...old.session, busy: false } }));
    };
  }, [data, valid, call]);

  const setSession = (session: Session) => data.set((current) => ({ ...current, session }));

  async function ask(s: Session) {
    const agent = choices.find((a) => a.id === s.agent);
    const question = s.question.trim();
    if (!valid || !chat || !agent || !question || s.busy || pending.current) return;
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

  useEffect(() => {
    if (!valid || !state.submit) return;
    // The composer already confirmed this question. Defer one task so a
    // development remount can clean up before any call is issued.
    const start = setTimeout(() => {
      if (!data.get().submit) return;
      data.set((old) => ({ ...old, submit: false }));
      void ask(data.get().session);
    }, 0);
    return () => clearTimeout(start);
  });
  if (loading) return <Waiting />;
  if (!valid)
    return <div className="p-4 text-sm text-fg2">{t("You cannot open a side conversation here.")}</div>;
  return (
    <Questions
      session={session}
      choices={choices}
      set={setSession}
      send={() => void ask(session)}
      visible={visible}
    />
  );
}

function Questions({
  session: s,
  choices,
  set,
  send,
  visible,
}: {
  session: Session;
  choices: Agent[];
  set: (s: Session) => void;
  send: () => void;
  visible: boolean;
}) {
  const narrow = useNarrow() && window.__CHAUSAR__?.platform !== "desktop";
  const enterSends = useStore(prefs, (p) => p.enterSends) && !narrow;
  const agent = choices.find((a) => a.id === s.agent);
  const chosen = !!agent;
  const area = useRef<HTMLTextAreaElement>(null);
  const log = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
    if (narrow || !chosen || s.busy) return;
    // The conversation menu returns focus to its trigger when it closes.
    const frame = requestAnimationFrame(() => {
      if (area.current?.getClientRects().length) area.current.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [s.busy, s.exchanges, chosen, narrow]);
  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="space-y-2 border-b border-line p-4">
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
          autoFocus={!narrow && visible}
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
    </div>
  );
}
