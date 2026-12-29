import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import type { Message, RoutineLog, Run, WorkflowRunView } from "@/contracts";
import { useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, toastError } from "@/kit";
import { useCan } from "@/shell/role";
import { go, Link } from "@/shell/router";
import { readableChat, reportChat, useOccurrenceChat, useReportChat } from "./destination";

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

async function firstMessage(
  call: Call,
  workspace: string,
  conversation: string,
  authors: Authors,
  signal: AbortSignal,
) {
  if (!authors.size) return;
  let first: Message | undefined;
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
        message.workspace_id === workspace &&
        (!first || message.seq < first.seq) &&
        isReply(message, authors)
      )
        first = message;
    }
    before = messages.length === pageSize ? messages.at(-1)?.id : undefined;
  } while (before);
  if (!first) return;

  // Access can change while paging. Check both records again before navigating.
  const chat = await call("conversations.get", { id: conversation }, signal);
  if (!readableChat(chat, conversation, workspace)) return;
  const message = await call("messages.get", { id: first.id }, signal);
  if (
    message.id === first.id &&
    message.run_id === first.run_id &&
    message.conversation_id === conversation &&
    message.workspace_id === workspace &&
    isReply(message, authors)
  )
    return message;
}

function fromStep(ask: Run, occurrence: WorkflowRunView, workflow: string, step: string) {
  const actor = ask.actor;
  return (
    ask.kind === "ask" &&
    ask.workspace_id === occurrence.workspace_id &&
    actor.kind === "workflow" &&
    actor.workflow_id === workflow &&
    actor.run_id === occurrence.id &&
    actor.step === step
  );
}

export async function firstRoutineReply(call: Call, log: RoutineLog, signal: AbortSignal) {
  const destination = reportChat(log);
  if (!destination || !log.run_id || log.outcome === "nothing_new") return;
  const occurrence = await call("workflows.run_get", { id: log.run_id }, signal);
  const current = occurrence.routine_log;
  if (
    occurrence.id !== log.run_id ||
    occurrence.routine_id !== log.routine_id ||
    occurrence.root_run_id !== occurrence.id ||
    !current ||
    current.id !== log.id ||
    current.run_id !== occurrence.id ||
    current.routine_id !== log.routine_id ||
    current.outcome === "nothing_new" ||
    reportChat(current) !== destination ||
    !!current.thread_id !== !!log.thread_id
  )
    return;
  const step = occurrence.definition.nodes?.find((node) => node.id === "work");
  if (step?.kind !== "agent" && step?.kind !== "model") return;

  // A continued occurrence can have more than one ask in the same chat.
  const authors: Authors = new Map();
  let beforeRun: string | undefined;
  do {
    const runs: Run[] = await call(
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
      if (run.conversation_id === destination && fromStep(run, occurrence, log.routine_id, "work"))
        authors.set(run.id, run.agent_id);
    }
    beforeRun = runs.length === pageSize ? runs.at(-1)?.id : undefined;
  } while (beforeRun);
  return firstMessage(call, occurrence.workspace_id, destination, authors, signal);
}

// Web routines are published workflows. Only the completed agent step owns
// this id. Trigger fields, workflow output and pinned examples are untrusted.
function responseId(run: WorkflowRunView) {
  const step = run.steps.find((s) => s.node_id === "respond" && s.iter === "");
  if (
    !run.workflow_id ||
    run.routine_id ||
    run.root_run_id !== run.id ||
    run.cause.source !== "webhook" ||
    run.mode !== "live" ||
    run.state !== "done" ||
    !step ||
    step.run_id !== run.id ||
    step.kind !== "agent" ||
    step.tag !== "respond" ||
    step.state !== "done" ||
    step.pinned
  )
    return;
  const output = step.output;
  if (output && typeof output === "object" && "run_id" in output && typeof output.run_id === "string")
    return output.run_id;
}

export function responseChat(run: WorkflowRunView, ask?: Run) {
  if (
    ask &&
    run.workflow_id &&
    ask.id === responseId(run) &&
    ask.state === "done" &&
    fromStep(ask, run, run.workflow_id, "respond")
  )
    return ask.conversation_id;
}

export async function firstWebhookReply(
  call: Call,
  run: WorkflowRunView,
  destination: string,
  signal: AbortSignal,
) {
  const fresh = await call("workflows.run_get", { id: run.id }, signal);
  const id = responseId(fresh);
  if (
    !id ||
    id !== responseId(run) ||
    fresh.id !== run.id ||
    fresh.workspace_id !== run.workspace_id ||
    fresh.workflow_id !== run.workflow_id
  )
    return;
  const ask = await call("runs.get", { id }, signal);
  if (responseChat(fresh, ask) !== destination) return;
  return firstMessage(call, fresh.workspace_id, destination, new Map([[ask.id, ask.agent_id]]), signal);
}

const commonReads = ["conversations.get", "messages.list", "workflows.run_get", "messages.get"] as const;

function useReplyReads(op: "runs.list" | "runs.get") {
  const can = useCan();
  const reads = [...commonReads, op];
  return useHasAll(reads) && reads.every(can);
}

export function WebhookReply({ run }: { run: WorkflowRunView }) {
  const id = responseId(run);
  const allowed = useReplyReads("runs.get");
  const ask = useOp("runs.get", { id: id ?? "" }, { enabled: allowed && !!id, topics: ["conversations"] });
  const destination = allowed && !ask.error && id ? responseChat(run, ask.data) : undefined;
  const chat = useReportChat(destination);
  if (!chat || !destination) return <span>{t("Conversation unavailable")}</span>;
  return (
    <>
      <span className="min-w-0 wrap-anywhere">
        {t("Chat · {name}", { name: chat.title || t("The conversation") })}
      </span>
      <OpenReply
        key={destination}
        chat={destination}
        occurrence={run.id}
        find={(call, signal) => firstWebhookReply(call, run, destination, signal)}
      />
    </>
  );
}

export function HistoryChat({ log }: { log: RoutineLog }) {
  const chat = useOccurrenceChat(log);
  const allowed = useReplyReads("runs.list");
  if (!chat) return null;
  return (
    <>
      {allowed && log.agent_step && log.outcome !== "nothing_new" && log.outcome !== "completed" && (
        <OpenReply
          key={chat.id}
          chat={chat.id}
          occurrence={log.run_id}
          find={(call, signal) => firstRoutineReply(call, log, signal)}
        />
      )}
      {log.thread_id && (
        <Link className="text-sm text-link hover:underline" to={`/chat/${encodeURIComponent(chat.id)}`}>
          {t("See the conversation")}
        </Link>
      )}
    </>
  );
}

function OpenReply({
  find,
  chat,
  occurrence,
}: {
  chat: string;
  occurrence?: string | null;
  find: (call: Call, signal: AbortSignal) => Promise<Message | undefined>;
}) {
  const call = useCall();
  const cache = useQueryClient();
  const workspace = useWorkspace().id;
  function unavailable() {
    // The change that revoked access may itself be private. Discard the
    // cached title, note and run result before asking for them again.
    void cache.resetQueries({ queryKey: ["conversations.get", workspace, { id: chat }] });
    if (occurrence)
      void cache.resetQueries({ queryKey: ["workflows.run_get", workspace, { id: occurrence }] });
    toastError({ message: t("Could not reach that message.") });
  }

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
      const reply = await find(call, signal);
      if (signal.aborted) return;
      if (!reply) return unavailable();
      go(`/chat/${encodeURIComponent(reply.conversation_id)}?message=${encodeURIComponent(reply.id)}`);
    } catch {
      if (!signal.aborted) unavailable();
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
