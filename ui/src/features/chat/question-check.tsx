import { useEffect, useEffectEvent, useState } from "react";
import { type Message, useCall, usePatch } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { recentMessages, useOpenTranscript } from "./live";
import type { AnswerDraft } from "./question-draft";

// The reply may have been lost after the answer was recorded. Read just this
// message, including when it has scrolled out of the latest page. Never resend.
export function QuestionCheck({
  message,
  id,
  draft,
  fromHome,
}: {
  message: Message;
  id: string;
  draft: AnswerDraft;
  fromHome?: boolean;
}) {
  const { store } = useOpenTranscript(message.conversation_id);
  const call = useCall();
  const patch = usePatch();
  const [attempt, retry] = useState(0);
  const [failed, setFailed] = useState(false);
  const { id: source, workspace_id, conversation_id, run_id } = message;
  const accept = useEffectEvent((current: Message) => {
    if (
      message.sender.kind !== "agent" ||
      current.sender.kind !== "agent" ||
      current.sender.agent_id !== message.sender.agent_id ||
      current.updated_at < message.updated_at ||
      (!fromHome && !store.has(source))
    )
      return false;
    // Home reads the same recent page without opening or marking the chat read.
    patch("messages.list", recentMessages(conversation_id), (messages) =>
      messages.map((m) => (m.id === source && m.updated_at <= current.updated_at ? current : m)),
    );
    if (store.has(source)) store.put([current]);
    return true;
  });
  useEffect(() => {
    const work = new AbortController();
    call("messages.get", { id: source }, work.signal).then(
      (current) => {
        if (work.signal.aborted) return;
        const part = current.parts.find((p) => p.type === "question" && p.id === id);
        if (
          current.id !== source ||
          current.workspace_id !== workspace_id ||
          current.conversation_id !== conversation_id ||
          current.run_id !== run_id ||
          part?.type !== "question" ||
          !accept(current)
        ) {
          setFailed(true);
          return;
        }
        if (!part.gone && part.answer == null) draft.set((d) => ({ ...d, checked: true }));
      },
      () => {
        if (!work.signal.aborted) setFailed(true);
      },
    );
    return () => work.abort();
  }, [call, source, workspace_id, conversation_id, run_id, id, store, draft, attempt]);
  return (
    <div className="mt-2 text-sm text-fg2" role="status">
      {failed ? (
        <Button
          onClick={() => {
            setFailed(false);
            retry(attempt + 1);
          }}
        >
          {t("Check for an answer")}
        </Button>
      ) : (
        t("Checking whether this question was answered")
      )}
    </div>
  );
}
