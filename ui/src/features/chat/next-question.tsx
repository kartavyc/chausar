import { Lightbulb, X } from "lucide-react";
import { type RefObject, useEffect, useState } from "react";
import type { Conversation, Message } from "@/contracts";
import { asError, useCall, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, IconButton, Spinner, store, useStore } from "@/kit";
import type { DraftStore } from "./drafts";

// Only preferences and ids cross window boundaries. Never persist a suggested question.
type Preference = { enabled?: boolean; last?: string };
const preferences = store<Record<string, Preference>>("chausar.next-question", {});

type Props = {
  chat: Conversation;
  messages: Message[];
  source: DraftStore;
  identity: string;
  input: RefObject<HTMLTextAreaElement | null>;
};

export function NextQuestion(props: Props) {
  const { chat, messages, identity } = props;
  const available = useHas("conversations.suggest");
  const reply = messages.at(-1);
  const question = messages.at(-2);
  if (
    !available ||
    chat.kind !== "direct" ||
    chat.state !== "open" ||
    chat.active.length ||
    chat.queued ||
    chat.agent_ids.length !== 1 ||
    !reply ||
    !question ||
    reply.sender.kind !== "agent" ||
    reply.sender.agent_id !== chat.agent_ids[0] ||
    question.sender.kind !== "owner" ||
    !reply.run_id ||
    !reply.provenance?.provider ||
    reply.edited_at ||
    question.edited_at ||
    question.reply_to ||
    question.state !== "complete" ||
    reply.state !== "complete" ||
    question.parts.length !== 1 ||
    question.parts[0]?.type !== "text" ||
    !reply.parts.some((p) => p.type === "text")
  )
    return null;
  const key = JSON.stringify([
    identity,
    chat.choice,
    chat.agent_ids,
    reply.id,
    question.id,
    reply.updated_at,
    question.updated_at,
  ]);
  return <Offer key={key} {...props} question={question} reply={reply} />;
}

function Offer({
  chat,
  identity,
  source,
  input,
  question,
  reply,
}: Props & { question: Message; reply: Message }) {
  const call = useCall();
  const pref = useStore(preferences, (s) => s[identity]);
  const save = (patch: Preference) =>
    preferences.set((s) => ({ ...s, [identity]: { ...s[identity], ...patch } }));
  const [attempt, ask] = useState(0);
  const [suggestion, set] = useState<string>();
  const [problem, report] = useState<string>();
  const [busy, pending] = useState(false);
  const [hide, dismiss] = useState(false);
  const [recent] = useState(() => Math.abs(Date.now() - reply.created_at) < 60000);
  const auto = !attempt && !!pref?.enabled && recent;
  const close = () => {
    save({ last: reply.id });
    dismiss(true);
  };
  useEffect(() => {
    if (hide || (!attempt && !auto)) return;
    const controller = new AbortController();
    // Let the last message settle, then ensure this tab is the only one offering it.
    const timer = window.setTimeout(
      () => {
        if (document.hidden || controller.signal.aborted || source.get().text || source.get().files.length)
          return;
        if (!attempt && preferences.get()[identity]?.last === reply.id) return;
        preferences.set((s) => ({ ...s, [identity]: { ...s[identity], last: reply.id } }));
        pending(true);
        report(undefined);
        void call(
          "conversations.suggest",
          { conversation_id: chat.id, question_id: question.id, reply_id: reply.id },
          controller.signal,
        )
          .then(
            (text) => {
              if (controller.signal.aborted) return;
              if (text) set(text);
              else if (attempt) report(t("No new question for this reply."));
            },
            (e) => {
              if (!controller.signal.aborted && attempt) report(asError(e).message);
            },
          )
          .finally(() => {
            if (!controller.signal.aborted) pending(false);
          });
      },
      attempt ? 0 : 500,
    );
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [attempt, auto, hide, identity, call, source, chat.id, reply.id, question.id]);
  const acceptQuestion = () => {
    if (!suggestion || source.get().text || source.get().files.length) return;
    source.set((d) => (d.text || d.files.length ? d : { ...d, text: suggestion }));
    close();
    input.current?.focus();
  };
  useEffect(() => {
    const el = input.current;
    if (!el || !suggestion || hide) return;
    const key = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        event.repeat ||
        el.getAttribute("aria-expanded") === "true" ||
        source.get().text ||
        source.get().files.length
      )
        return;
      if (event.key !== "Tab" && event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") close();
      else acceptQuestion();
    };
    el.addEventListener("keydown", key);
    return () => el.removeEventListener("keydown", key);
  });
  if (hide) return null;
  const display = !!(suggestion || problem || busy);
  return (
    <div
      className={
        display || pref?.enabled
          ? "flex basis-full flex-wrap items-center gap-x-3 gap-y-1 px-1 py-1 text-sm text-mute"
          : "ml-auto"
      }
    >
      {busy ? (
        <Spinner label={t("Thinking of a question")} />
      ) : suggestion ? (
        <button
          type="button"
          className="flex min-w-0 flex-1 items-center gap-2 rounded-md bg-inner px-2 py-1.5 text-left text-fg2 hover:bg-hover"
          onClick={acceptQuestion}
          title={t("Add to your draft")}
        >
          <Lightbulb size={15} className="shrink-0" />
          <span className="flex-1 wrap-anywhere">{suggestion}</span>
          <kbd className="rounded border bg-surface px-1 text-xs narrow:hidden">{t("Tab")}</kbd>
        </button>
      ) : problem ? (
        <span role="status">{problem}</span>
      ) : (
        pref?.last !== reply.id && (
          <Button kind="ghost" size="sm" className="px-1.5! @min-[34rem]:px-2.5!" onClick={() => ask(1)}>
            <Lightbulb size={14} aria-hidden className="hidden @min-[34rem]:inline" />
            {t("Suggest a follow-up")}
          </Button>
        )
      )}
      {display && <IconButton size="sm" icon={X} label={t("Dismiss suggestion")} onClick={close} />}
      {!busy && (display || pref?.enabled) && (
        <div className="flex basis-full flex-wrap items-center gap-x-2 gap-y-1 text-xs">
          <Checkbox
            label={t("Suggest after each reply here")}
            checked={!!pref?.enabled}
            onChange={(enabled) => save({ enabled, last: reply.id })}
          />
          <span>{t("Uses one extra AI request. Nothing sends automatically.")}</span>
        </div>
      )}
    </div>
  );
}
