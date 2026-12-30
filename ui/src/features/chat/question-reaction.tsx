import { ChatOrigin } from "./decision-chat";
import { useState } from "react";
import { language, t } from "@/i18n";
import { Button, Dialog } from "@/kit";

const choices = [
  { emoji: "👍", label: "Yes" },
  { emoji: "👎", label: "No" },
] as const;

export function QuestionReaction({
  question,
  busy,
  onAnswer,
}: {
  question: string;
  busy: boolean;
  onAnswer: (text: string) => Promise<void>;
}) {
  const [picked, pick] = useState<{ emoji: string; text: string }>();
  const hindi = language() === "hi";
  const label = hindi ? "इमोजी से जवाब दें" : "Answer with a reaction";
  return (
    <div role="group" aria-label={label} className="flex flex-wrap items-center gap-2 text-sm">
      <span className="text-mute">{label}</span>
      {choices.map(({ emoji, label }) => (
        <Button
          key={emoji}
          type="button"
          kind="ghost"
          size="sm"
          disabled={busy}
          onClick={() => pick({ emoji, text: t(label) })}
        >
          <span aria-hidden="true">{emoji}</span> {t(label)}
        </Button>
      ))}
      {picked && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!open) pick(undefined);
          }}
          title={hindi ? "जवाब की समीक्षा करें" : "Review answer"}
          actions={
            <>
              <Button type="button" onClick={() => pick(undefined)}>
                {t("Cancel")}
              </Button>
              <Button type="button" kind="primary" busy={busy} onClick={() => void onAnswer(picked.text)}>
                {t("Answer")}
              </Button>
            </>
          }
        >
          <ChatOrigin />
          <p className="whitespace-pre-wrap wrap-anywhere" dir="auto">
            {question}
          </p>
          <p className="mt-3 font-medium">
            <span aria-hidden="true">{picked.emoji}</span> {picked.text}
          </p>
        </Dialog>
      )}
    </div>
  );
}
