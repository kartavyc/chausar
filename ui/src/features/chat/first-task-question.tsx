import { useRef, useState } from "react";
import type { MessageSend, Part } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Input } from "@/kit";

export function FirstTaskQuestion({
  part,
  conversation,
  message,
  agent,
}: {
  part: Extract<Part, { type: "question" }>;
  conversation?: string;
  message?: string;
  agent?: string;
}) {
  const send = useAction("messages.send", { quiet: true });
  const [own, setOwn] = useState("");
  const sending = useRef(false);
  const maySend = agent && conversation && message && !part.gone && part.id === `first_task:${message}`;
  const answer = part.answer ?? (send.isSuccess ? send.variables.text : null);
  const submit = async (words: string) => {
    const text = words.trim();
    if (!maySend || answer != null || sending.current || !text) return;
    const request: MessageSend = {
      request_id: part.id,
      conversation_id: conversation,
      expected_agents: [agent],
      reply_to: message,
      text,
    };
    sending.current = true;
    try {
      await send.mutateAsync(request);
    } catch {
      sending.current = false;
    }
  };
  return (
    <section aria-label={t("First task")} className="my-3 rounded-lg border bg-surface p-4">
      <p className="font-semibold" dir="auto">
        {part.text}
      </p>
      {answer != null ? (
        <p className="mt-2 whitespace-pre-wrap wrap-anywhere text-fg2" dir="auto">
          {answer}
        </p>
      ) : maySend ? (
        <form
          className="mt-3 space-y-3"
          onSubmit={(e) => {
            e.preventDefault();
            void submit(own);
          }}
        >
          <div className="flex flex-col items-start gap-2">
            {part.options?.map((option) => (
              <Button
                key={option}
                className="h-auto min-h-9 max-w-full py-1.5 text-start whitespace-normal"
                disabled={send.isPending}
                onClick={() => void submit(option)}
              >
                {option}
              </Button>
            ))}
          </div>
          <div className="flex gap-2">
            <Input
              className="min-w-0 flex-1"
              disabled={send.isPending}
              aria-label={t("Your answer")}
              placeholder={t("Or say it your way")}
              value={own}
              onChange={(e) => setOwn(e.target.value)}
            />
            <Button type="submit" kind="primary" busy={send.isPending} disabled={!own.trim()}>
              {t("Send")}
            </Button>
          </div>
          {send.error && <ErrorNote error={send.error} />}
        </form>
      ) : (
        <p className="mt-2 text-sm text-mute">{t("Waiting for an answer from someone who works here.")}</p>
      )}
    </section>
  );
}
