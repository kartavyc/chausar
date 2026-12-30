import { useQueries } from "@tanstack/react-query";
import { useMemo } from "react";
import { opQuery, useEngine, useHas, useOp } from "@/engine";
import { useOwner } from "@/shell/role";
import type { useTranscript } from "./live";
import { CircleHelp, Hand, ShieldQuestion } from "lucide-react";
import type { Approval, ChatHandoff, Conversation, Message, Part } from "@/contracts";
import { heading, requestedHere } from "@/features/approvals/who";
import { t } from "@/i18n";
import { Button } from "@/kit";

type PendingQuestion = { id: string; text: string; message: string; row: number };
type PendingApproval = PendingQuestion & { approval: true };

export function pendingQuestions(
  messages: readonly Message[],
  partsOf: (message: string) => readonly Part[],
  chat?: Conversation,
): PendingQuestion[] {
  const seen = new Set<string>();
  return messages.flatMap((message, row) => {
    if (message.sender.kind !== "agent") return [];
    if (
      chat &&
      (!message.run_id || message.workspace_id !== chat.workspace_id || message.conversation_id !== chat.id)
    )
      return [];
    const parts = partsOf(message.id);
    if (parts.some((p) => p.type === "imported_turn")) return [];
    return parts.flatMap((part) => {
      if (
        part.type !== "question" ||
        !part.id.startsWith("qst_") ||
        part.answer != null ||
        part.gone ||
        seen.has(part.id)
      )
        return [];
      seen.add(part.id);
      return [{ id: part.id, text: part.text, message: message.id, row }];
    });
  });
}

// A tool's name, output or approval_id never creates an actionable shortcut.
// Match a real card to its still-pending request and the run that wrote it.
export function pendingApprovals(
  chat: Conversation,
  messages: readonly Message[],
  partsOf: (message: string) => readonly Part[],
  pending: readonly Approval[],
): PendingApproval[] {
  const requests = new Map(
    pending
      .filter((a) => a.workspace_id === chat.workspace_id && a.state === "pending")
      .map((a) => [a.id, a]),
  );
  const result: PendingApproval[] = [];
  for (const [row, message] of messages.entries()) {
    if (!requests.size) break;
    if (
      message.workspace_id !== chat.workspace_id ||
      message.conversation_id !== chat.id ||
      message.sender.kind !== "agent" ||
      !message.run_id
    )
      continue;
    const parts = partsOf(message.id);
    if (parts.some((p) => p.type === "imported_turn")) continue;
    for (const part of parts) {
      if (part.type !== "card" || part.kind !== "approval" || typeof part.id !== "string") continue;
      const a = requests.get(part.id);
      if (!a || !requestedHere(a, message)) continue;
      result.push({ id: a.id, message: message.id, row, approval: true, text: heading(a) });
      requests.delete(a.id);
    }
  }
  return result;
}

export function usePendingApprovals(
  conversation: Conversation,
  { messages, store }: ReturnType<typeof useTranscript>,
  enabled: boolean,
) {
  const workspace = conversation.workspace_id;
  const hasCard = useMemo(
    () =>
      messages.some(
        (m) =>
          m.sender.kind === "agent" &&
          m.run_id &&
          store.partsOf(m.id).some((p) => p.type === "card" && p.kind === "approval"),
      ),
    [messages, store],
  );
  const engine = useEngine();
  const canReview = useHas("approvals.get");
  const review = useOwner() && canReview && enabled && hasCard;
  const waiting = useOp("approvals.list", { state: "pending" }, { enabled: !!review });
  const candidates = useMemo(
    () =>
      review && !waiting.error && waiting.data
        ? pendingApprovals(conversation, messages, (id) => store.partsOf(id), waiting.data)
        : [],
    [conversation, messages, store, review, waiting.error, waiting.data],
  );
  // Observe the same reads as the cards. A deadline check can close a
  // request before a worker emits an event or the pending list changes.
  return useQueries({
    queries: candidates.map(({ id }) => opQuery(engine, workspace, "approvals.get", { id })),
    combine: (results) =>
      candidates.filter(({ id }, i) => {
        const result = results[i];
        return (
          !result?.error &&
          result?.data?.id === id &&
          result.data.workspace_id === workspace &&
          result.data.state === "pending"
        );
      }),
  });
}

export function PendingQuestions({
  questions,
  approvals = [],
  handoffs = [],
  open,
}: {
  questions: readonly PendingQuestion[];
  approvals?: readonly PendingApproval[];
  handoffs?: readonly ChatHandoff[];
  open: (item: PendingQuestion | PendingApproval) => void;
}) {
  const tabs = handoffs.filter((item) => item.live);
  const mixed = approvals.length > 0 || tabs.length > 0;
  if (!questions.length && approvals.length + tabs.length < 2) return null;
  const label = mixed ? t("Open requests") : t("Open questions");
  return (
    <nav
      aria-label={label}
      className="flex min-w-0 shrink-0 items-center gap-2 border-b border-line bg-surface px-4 py-1.5"
    >
      <span aria-hidden="true" className="max-w-1/3 shrink-0 truncate text-xs font-medium text-fg2">
        {label}
      </span>
      <ul className="flex min-w-0 gap-2 overflow-x-auto p-0.5">
        {[...questions, ...approvals].map((item) => {
          const approval = "approval" in item;
          return (
            <li key={item.id} className="max-w-full shrink-0">
              <Button
                size="sm"
                className="max-w-full"
                icon={approval ? ShieldQuestion : CircleHelp}
                onClick={() => open(item)}
              >
                <bdi className="max-w-60 truncate">
                  {approval ? t("Review approval · {target}", { target: item.text }) : item.text}
                </bdi>
              </Button>
            </li>
          );
        })}
        {handoffs.map((item, index) =>
          item.live ? (
            <li key={item.request} className="max-w-full shrink-0">
              <Button
                size="sm"
                icon={Hand}
                className="max-w-full"
                onClick={(event) => {
                  const card = event.currentTarget
                    .closest("[data-decision-chat]")
                    ?.querySelector<HTMLElement>(`[data-chat-handoff="${CSS.escape(item.request)}"]`);
                  card?.scrollIntoView({ block: "nearest" });
                  card?.focus({ preventScroll: true });
                }}
              >
                <span className="truncate">
                  {handoffs.length > 1 ? t("Browser handoff {n}", { n: index + 1 }) : t("Browser handoff")}
                </span>
              </Button>
            </li>
          ) : null,
        )}
      </ul>
    </nav>
  );
}
