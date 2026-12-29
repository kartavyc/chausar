import { useEffect, useState } from "react";
import { type Message, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useOpenTranscript } from "./live";
import type { AnswerDraft } from "./question-draft";

// The reply may have been lost after the answer was recorded. Read just this
// message, including when it has scrolled out of the latest page. Never resend.
export function QuestionCheck({ message, id, draft }: { message: Message; id: string; draft: AnswerDraft }) {
  const { store } = useOpenTranscript(message.conversation_id);
  const call = useCall();
  const [attempt, retry] = useState(0);
  const [failed, setFailed] = useState(false);
  const { id: source, workspace_id, conversation_id, run_id } = message;
  useEffect(() => {
    const work = new AbortController();
    call("messages.get", { id: source }, work.signal).then(
      (current) => {
        if (work.signal.aborted) return;
        const part = current.parts.find((p) => p.type === "question" && p.id === id);
        if (
          !store.has(source) ||
          current.id !== source ||
          current.workspace_id !== workspace_id ||
          current.conversation_id !== conversation_id ||
          current.run_id !== run_id ||
          current.sender.kind !== "agent" ||
          part?.type !== "question"
        ) {
          setFailed(true);
          return;
        }
        store.put([current]);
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
