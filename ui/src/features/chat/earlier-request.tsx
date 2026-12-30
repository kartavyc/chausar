import { ChevronRight } from "lucide-react";
import type { ReactNode } from "react";
import type { Message, Part } from "@/engine";
import { requested } from "@/features/connections/required";
import { t } from "@/i18n";
import { isConnectionRequest } from "./tool-progress";

// Only group a standalone request with its own trailing message. Mixed replies
// can contain other work, errors or decisions that must stay in view.
export function requestHistory(message: Message | undefined, parts: Part[]) {
  if (message?.sender.kind !== "agent" || message.state === "writing") return;
  const [first, second, third] = parts;
  if (
    first?.type === "question" &&
    first.id.startsWith("qst_") &&
    (first.answer != null || first.gone) &&
    second?.type === "text" &&
    parts.length === 2
  )
    return "question";
  if (
    first?.type === "card" &&
    first.kind === "connection" &&
    typeof first.id === "string" &&
    requested(first.id) &&
    second?.type === "tool" &&
    (second.state === "failed" || second.state === "interrupted") &&
    isConnectionRequest(message, second) &&
    third?.type === "text" &&
    parts.length === 3
  )
    return "connection";
}

export function EarlierRequest({
  connection,
  expanded,
  children,
}: {
  connection?: boolean;
  expanded?: boolean;
  children: ReactNode;
}) {
  return (
    <details open={expanded} className="group/request my-1 text-sm text-fg2">
      <summary className="-ml-1.5 flex min-h-8 w-fit max-w-full cursor-pointer list-none items-center gap-1.5 rounded-md px-1.5 hover:bg-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent [&::-webkit-details-marker]:hidden">
        <ChevronRight
          size={15}
          aria-hidden
          className="shrink-0 group-open/request:rotate-90 motion-safe:transition-transform"
        />
        {connection ? t("Earlier connection request") : t("Earlier message")}
      </summary>
      <div className="my-1 border-l border-line-strong pl-3">{children}</div>
    </details>
  );
}
