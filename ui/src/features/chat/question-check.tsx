import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { type Message, type QuestionPart, useCall, usePatch } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { recentMessages, useOpenTranscript } from "./live";
import type { AnswerDraft } from "./question-draft";

// Read the exact saved part. A missed answer event can leave an apparently
// open card even after reconnect, especially outside the most recent page.
export function useQuestionReader(message: Message, question: QuestionPart, fromHome?: boolean) {
  const { store } = useOpenTranscript(message.conversation_id);
  const call = useCall();
  const patch = usePatch();
  const active = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    const work = new AbortController();
    active.current = work;
    return () => work.abort();
  }, [store, call]);
  return async (cancel?: AbortSignal) => {
    const signal = active.current?.signal;
    if (!signal || signal.aborted) return;
    const current = await call("messages.get", { id: message.id }, cancel ?? signal).catch(() => undefined);
    if (
      signal.aborted ||
      cancel?.aborted ||
      !current ||
      current.id !== message.id ||
      current.workspace_id !== message.workspace_id ||
      current.conversation_id !== message.conversation_id ||
      !message.run_id ||
      current.run_id !== message.run_id ||
      message.sender.kind !== "agent" ||
      current.sender.kind !== "agent" ||
      current.sender.agent_id !== message.sender.agent_id ||
      current.updated_at < message.updated_at ||
      (!fromHome && !store.has(message.id))
    )
      return;
    const part = current.parts.find((p) => p.type === "question" && p.id === question.id);
    if (part?.type !== "question") return;
    const same =
      part.text === question.text &&
      !!part.multiple === !!question.multiple &&
      JSON.stringify(part.options ?? []) === JSON.stringify(question.options ?? []);
    if (same && !part.gone && part.answer == null) return "open";
    // Home shares the recent page but must not open the chat or mark it read.
    patch("messages.list", recentMessages(message.conversation_id), (messages) =>
      messages.map((m) => (m.id === message.id && m.updated_at <= current.updated_at ? current : m)),
    );
    if (store.has(message.id)) store.put([current]);
    return "changed";
  };
}

export type ReadQuestion = ReturnType<typeof useQuestionReader>;

// A lost acknowledgement only triggers a read. Never retry the answer.
export function QuestionCheck({ read, draft }: { read: ReadQuestion; draft: AnswerDraft }) {
  const [attempt, retry] = useState(0);
  const [failed, setFailed] = useState(false);
  const check = useEffectEvent(read);
  useEffect(() => {
    const work = new AbortController();
    void check(work.signal).then((result) => {
      if (work.signal.aborted) return;
      if (!result) setFailed(true);
      else if (result === "open") draft.set((d) => ({ ...d, checked: true }));
    });
    return () => work.abort();
  }, [draft, attempt]);
  return (
    <div className="mt-2 text-sm text-fg2" role="status">
      {failed ? (
        <>
          <p>{t("Could not check this question. Reconnect and check again before answering.")}</p>
          <Button
            onClick={() => {
              setFailed(false);
              retry(attempt + 1);
            }}
          >
            {t("Check for an answer")}
          </Button>
        </>
      ) : (
        t("Checking whether this question was answered")
      )}
    </div>
  );
}
