import { useEffect, useRef, useState } from "react";
import type { Message, RoutineLog } from "@/contracts";
import { useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, toastError } from "@/kit";
import { go } from "@/shell/router";
import { reportChat } from "./destination";

type Call = ReturnType<typeof useCall>;
type Authors = Map<string, string>;
const pageSize = 100;

function isReply(message: Message, authors: Authors) {
  return (
    !!message.run_id &&
    message.sender.kind === "agent" &&
    authors.get(message.run_id) === message.sender.agent_id &&
    message.state === "complete" &&
    message.parts.some((part) => {
      if (part.type === "text") return !["", "[SILENT]", "[forgotten]"].includes(part.text.trim());
      return ["file", "view", "paid_media", "question"].includes(part.type);
    })
  );
}

export async function firstRoutineReply(call: Call, log: RoutineLog, signal: AbortSignal) {
  if (!log.run_id || log.outcome === "nothing_new") return;
  const occurrence = await call("workflows.run_get", { id: log.run_id }, signal);
  if (
    occurrence.id !== log.run_id ||
    occurrence.routine_id !== log.routine_id ||
    occurrence.root_run_id !== occurrence.id
  )
    return;
  const step = occurrence.definition.nodes?.find((node) => node.id === "work");
  if (step?.kind !== "agent" && step?.kind !== "model") return;
  const savedChat = step.config?.conversation_id;
  const actual = occurrence.routine_log && reportChat(occurrence.routine_log);
  if (reportChat(log) && actual !== reportChat(log)) return;
  const destination = actual ?? (typeof savedChat === "string" ? savedChat : undefined);

  // A continued occurrence can have more than one agent run. Match the recorded
  // actor and saved destination, even when the routine has since been edited.
  const chats = new Map<string, Authors>();
  let beforeRun: string | undefined;
  do {
    const runs = await call(
      "runs.list",
      {
        conversation_id: destination,
        updated_from: occurrence.created_at,
        before_id: beforeRun,
        limit: pageSize,
      },
      signal,
    );
    for (const run of runs) {
      const actor = run.actor;
      if (
        run.kind !== "ask" ||
        run.workspace_id !== occurrence.workspace_id ||
        (destination && run.conversation_id !== destination) ||
        actor.kind !== "workflow" ||
        actor.workflow_id !== log.routine_id ||
        actor.run_id !== occurrence.id ||
        actor.step !== "work"
      )
        continue;
      const authors = chats.get(run.conversation_id) ?? new Map();
      authors.set(run.id, run.agent_id);
      chats.set(run.conversation_id, authors);
    }
    beforeRun = runs.length === pageSize ? runs.at(-1)?.id : undefined;
  } while (beforeRun);

  let first: Message | undefined;
  for (const [conversation, authors] of chats) {
    let before: string | undefined;
    do {
      const messages = await call(
        "messages.list",
        { conversation_id: conversation, before, limit: pageSize },
        signal,
      );
      for (const message of messages) {
        if (
          message.conversation_id === conversation &&
          message.workspace_id === occurrence.workspace_id &&
          (!first || message.seq < first.seq) &&
          isReply(message, authors)
        )
          first = message;
      }
      before = messages.length === pageSize ? messages.at(-1)?.id : undefined;
    } while (before);
  }
  if (!first) return;

  // Recheck both records after paging so a changed audience or removed reply
  // cannot turn a previous read into a navigable destination.
  await call("conversations.get", { id: first.conversation_id }, signal);
  const message = await call("messages.get", { id: first.id }, signal);
  const authors = chats.get(first.conversation_id);
  if (
    authors &&
    message.id === first.id &&
    message.run_id === first.run_id &&
    message.conversation_id === first.conversation_id &&
    message.workspace_id === occurrence.workspace_id &&
    isReply(message, authors)
  )
    return message;
}

export function HistoryChat({ log }: { log: RoutineLog }) {
  const call = useCall();
  const pending = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => () => pending.current?.abort(), [call]);

  async function open() {
    if (pending.current) return;
    const request = new AbortController();
    pending.current = request;
    const { signal } = request;
    setBusy(true);
    try {
      const reply = await firstRoutineReply(call, log, signal);
      if (signal.aborted) return;
      if (!reply) return toastError({ message: t("Could not reach that message.") });
      go(`/chat/${encodeURIComponent(reply.conversation_id)}?message=${encodeURIComponent(reply.id)}`);
    } catch {
      if (!signal.aborted) toastError({ message: t("Could not reach that message.") });
    } finally {
      pending.current = null;
      setBusy(false);
    }
  }

  return (
    <Button kind="ghost" size="sm" busy={busy} onClick={() => void open()}>
      {t("Open reply")}
    </Button>
  );
}
