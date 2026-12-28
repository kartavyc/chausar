import type { Message, Part } from "@/contracts";
import { t } from "@/i18n";
import { Button } from "@/kit";

type PendingQuestion = { id: string; text: string; message: string; row: number };

export function pendingQuestions(
  messages: readonly Message[],
  partsOf: (message: string) => readonly Part[],
): PendingQuestion[] {
  return messages.flatMap((message, row) =>
    message.sender.kind === "agent"
      ? partsOf(message.id).flatMap((part) =>
          part.type === "question" && part.id.startsWith("qst_") && part.answer == null && !part.gone
            ? [{ id: part.id, text: part.text, message: message.id, row }]
            : [],
        )
      : [],
  );
}

export function PendingQuestions({
  questions,
  open,
}: {
  questions: readonly PendingQuestion[];
  open: (question: PendingQuestion) => void;
}) {
  if (!questions.length) return null;
  const label = t("Open questions");
  return (
    <nav
      aria-label={label}
      className="flex shrink-0 items-center gap-2 border-b border-line bg-surface px-4 py-1.5"
    >
      <span aria-hidden="true" className="shrink-0 text-xs font-medium text-fg2">
        {label}
      </span>
      <ul className="flex min-w-0 gap-2 overflow-x-auto p-0.5">
        {questions.map((question) => (
          <li key={question.id} className="shrink-0">
            <Button size="sm" className="max-w-60" onClick={() => open(question)}>
              <bdi className="truncate">{question.text}</bdi>
            </Button>
          </li>
        ))}
      </ul>
    </nav>
  );
}
