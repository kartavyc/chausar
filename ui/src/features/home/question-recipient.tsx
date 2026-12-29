import { ChevronDown } from "lucide-react";
import { type ReactNode, useId } from "react";
import { mentions } from "@/features/chat/composer";
import { DraftModel } from "@/features/chat/draft-model";
import { useStore } from "@/kit";
import { PrimaryButton, type Primary } from "./primary";

export function QuestionRecipient({
  home,
  busy,
  children,
}: {
  home: Primary;
  busy: boolean;
  children: ReactNode;
}) {
  // Mentions override the saved recipient for this request only. Do not change
  // the saved draft, the target for tools or a separate voice conversation.
  const description = useId();
  const draft = useStore(home.source);
  const selected = draft.mentions;
  const addressed = selected?.length
    ? selected.flatMap((m) => home.active.filter((a) => a.id === m.id))
    : home.active.filter((a) => mentions(draft.text, a.name));
  const to = addressed.length || selected?.length ? addressed : undefined;
  return (
    <DraftModel
      value={{
        mentions: to,
        render: ({ summary, current, title, disabled, review, credit }) => (
          <div className="mb-1 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
            <PrimaryButton home={home} busy={busy} today addressed={to} />
            <div className="ml-auto flex min-w-0 max-w-full flex-wrap items-center justify-end gap-x-1">
              {credit}
              <button
                type="button"
                aria-label={current + " · " + title}
                aria-describedby={summary !== current ? description : undefined}
                title={current}
                aria-haspopup="dialog"
                disabled={disabled}
                className="inline-flex min-w-0 max-w-full items-center gap-1 rounded-md px-2 py-1 text-end text-xs wrap-anywhere text-fg2 hover:bg-hover hover:text-fg touch:min-h-10"
                onClick={() => review()}
              >
                <span id={description}>{summary}</span>
                <ChevronDown size={13} className="shrink-0" aria-hidden />
              </button>
            </div>
          </div>
        ),
      }}
    >
      {children}
    </DraftModel>
  );
}
