import { useLayoutEffect, useRef, useState } from "react";
import type { Message, RunCall } from "@/contracts";
import { useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Textarea } from "@/kit";
import { useOwner } from "@/shell/role";
import { readOutput } from "../chat/outside";
import {
  type Task,
  type Snapshot,
  taskFrom,
  taskTool,
  matchesTask,
  connection,
  safeMessage,
  working,
} from "./task";
import { follow, type Outcome, type Scope } from "./follow";

export function ChatTasks({ message }: { message: Message }) {
  if (message.sender.kind !== "agent" || !message.run_id || message.state !== "complete") return null;
  const hasTask = message.parts.some((p) => p.type === "tool" && taskTool(p.name));
  return hasTask ? <SavedTasks run={message.run_id} message={message} /> : null;
}

// Runtime step IDs need not be engine call IDs. A step can narrow which
// recorded result to show, never supply the action or its destination.
function SavedTasks({ run, message }: { run: string; message: Message }) {
  const ws = useWorkspace();
  const owner = useOwner();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const allowed =
    owner === true && me.data?.host_owner === true && !me.error && message.workspace_id === ws.id;
  const calls = useOp(
    "runs.calls",
    { id: run },
    { enabled: allowed, topics: ["messages", "run_calls", "approvals"] },
  );
  if (!allowed || calls.error || !calls.data) return null;
  const tasks = new Map<string, Task>();
  const approvals = new Set(
    message.parts.flatMap((p) => (p.type === "card" && p.kind === "approval" ? [p.id] : [])),
  );
  for (const step of message.parts) {
    if (step.type !== "tool" || !taskTool(step.name)) continue;
    const candidates = calls.data.filter(
      (c) => c.run_id === run && c.name === step.name && c.state === "done",
    );
    const [piece] = readOutput(step.output).pieces;
    for (const call of candidates) {
      const task = taskFrom(call);
      if (!task) continue;
      if (
        call.approval_id
          ? !approvals.has(call.approval_id)
          : step.state !== "done" ||
            (candidates.length > 1 && (piece?.source !== call.name || !matchesTask(piece.value, task)))
      )
        continue;
      tasks.set(JSON.stringify([task.server, task.environment, task.thread]), task);
    }
  }
  return [...tasks].map(([key, task]) => <OwnerCard key={key} task={task} />);
}

function stateLabel(state: Snapshot["state"]) {
  return {
    queued: t("Queued"),
    preparing: t("Preparing"),
    starting: t("Starting"),
    running: t("Working"),
    waiting: t("Waiting for an answer in T3 Code"),
    completed: t("Done"),
    idle: t("Idle"),
    failed: t("Did not work"),
    cancelled: t("Cancelled"),
    interrupted: t("Interrupted"),
    rolled_back: t("Rolled back"),
    unknown: t("Status unknown"),
  }[state];
}
function notice(result: Outcome) {
  return {
    stopped: "",
    limit: t("Automatic checks ended. Check again for the latest status."),
    unavailable: t("Could not verify the task. Check the original connection and tool access."),
    changed: t("The task changed. Check its status before sending a follow-up."),
    accepted: t("T3 Code accepted your follow-up."),
    uncertain: t("Delivery is unconfirmed. Check the thread in T3 Code before sending anything else."),
    approval: t("Check Approvals before trying again."),
  }[result];
}

export function TaskCard({ call }: { call: RunCall }) {
  const task = taskFrom(call);
  return task ? <OwnerCard key={call.id} task={task} /> : null;
}

function OwnerCard({ task }: { task: Task }) {
  const ws = useWorkspace();
  const owner = useOwner();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const supported = useHasAll(["tools.call", "mcp.list", "runs.calls"]);
  const allowed = owner && me.data?.host_owner === true && !me.error && supported && ws.state === "active";
  const servers = useOp("mcp.list", {}, { enabled: !!allowed, topics: ["mcp_servers"] });
  if (!allowed) return null;
  const tools = !servers.error && servers.data && connection(task, ws.id, servers.data);
  const scope = tools && { task, workspace: ws.id, tools };
  return (
    <section
      className="my-2 max-w-lg space-y-2 rounded-lg border border-line bg-surface p-3 text-sm wrap-anywhere"
      aria-label={t("T3 Code task")}
    >
      <h4 className="font-medium">{t("T3 Code task")}</h4>
      <Target task={task} />
      {scope ? (
        <Controls key={JSON.stringify(scope)} scope={scope} />
      ) : (
        <>
          <p>{t("Recorded status") + " · " + stateLabel(task.initial.state)}</p>
          {!servers.isLoading && (
            <p className="text-fg2">
              {t(
                "In Connections, check the original account and confirm that t3_thread_read only reads data.",
              )}
            </p>
          )}
        </>
      )}
    </section>
  );
}

function Target({ task }: { task: Task }) {
  return (
    <p className="text-fg2 wrap-anywhere">
      {t("Connection")} · <bdi>{task.namespace}</bdi>
      <br />
      {t("Environment")} · <bdi>{task.environment ?? t("Connection default")}</bdi>
      <br />
      {t("Thread")} · <bdi>{task.thread}</bdi>
    </p>
  );
}

function Controls({ scope }: { scope: Scope }) {
  const call = useCall();
  const [latest, show] = useState<Snapshot>();
  const [result, setResult] = useState<Outcome>("stopped");
  const [draft, edit] = useState("");
  const [review, setReview] = useState(false);
  const [busy, setBusy] = useState<"once" | "watch" | "send">();
  const operation = useRef<AbortController | null>(null);
  const current = latest ?? scope.task.initial;
  const frozen = result === "uncertain" || result === "approval";

  useLayoutEffect(() => {
    function hidden() {
      if (document.hidden) {
        setReview(false);
        operation.current?.abort("stop");
      }
    }
    document.addEventListener("visibilitychange", hidden);
    return () => {
      document.removeEventListener("visibilitychange", hidden);
      operation.current?.abort("stop");
      operation.current = null;
    };
  }, [call]);

  async function start(mode: "once" | "watch" | "send") {
    if (
      operation.current ||
      document.hidden ||
      (mode === "send" && (!review || frozen || !safeMessage(draft)))
    )
      return;
    const op = new AbortController();
    operation.current = op;
    setReview(false);
    setBusy(mode);
    if (!frozen) setResult("stopped");
    const timeout = setTimeout(() => op.abort(), mode === "watch" ? 90000 : 30000);
    const outcome = await follow(
      call,
      scope,
      current,
      mode === "send" ? { reply: draft } : mode,
      op.signal,
      show,
    );
    clearTimeout(timeout);
    if (operation.current !== op) return;
    operation.current = null;
    setBusy(undefined);
    if (!frozen) setResult(outcome);
    if (outcome === "accepted") edit("");
  }

  return (
    <>
      <div role="status" className="space-y-1">
        <p className="font-medium">
          {latest ? t("Last checked") : t("Recorded status")} · {stateLabel(current.state)}
        </p>
        {current.run && (
          <p className="text-xs text-mute">
            {t("Task run")} · <bdi>{current.run}</bdi>
          </p>
        )}
        {result !== "stopped" && <p>{notice(result)}</p>}
      </div>
      <div className="flex flex-wrap gap-2">
        {busy === "watch" ? (
          <Button size="sm" onClick={() => operation.current?.abort("stop")}>
            {t("Stop checking")}
          </Button>
        ) : (
          <>
            <Button size="sm" disabled={!!busy} busy={busy === "once"} onClick={() => void start("once")}>
              {t("Check status")}
            </Button>
            {working(current.state) && (
              <Button size="sm" disabled={!!busy} onClick={() => void start("watch")}>
                {t("Check every 5 seconds, up to 12 times")}
              </Button>
            )}
          </>
        )}
      </div>
      {!scope.tools.send ? (
        <p className="text-fg2">{t("Follow-ups need access to t3_thread_send with delivery tracking.")}</p>
      ) : (
        !frozen &&
        (latest?.canReply && result !== "unavailable" ? (
          <>
            <Field label={t("Follow-up for this thread")}>
              <Textarea
                rows={3}
                maxLength={4000}
                disabled={!!busy}
                value={draft}
                onChange={(e) => edit(e.target.value)}
              />
            </Field>
            {draft.trim() && !safeMessage(draft) && (
              <p role="alert">{t("Remove private keys, passwords or hidden characters before sending.")}</p>
            )}
            <Button
              size="sm"
              disabled={!!busy || !safeMessage(draft)}
              busy={busy === "send"}
              onClick={() => setReview(true)}
            >
              {t("Review follow-up")}
            </Button>
            {review && (
              <Dialog
                open
                title={t("Send a follow-up to T3 Code?")}
                onOpenChange={setReview}
                actions={
                  <>
                    <Button onClick={() => setReview(false)}>{t("Cancel")}</Button>
                    <Button kind="primary" onClick={() => void start("send")}>
                      {t("Send follow-up")}
                    </Button>
                  </>
                }
              >
                <Target task={scope.task} />
                <p className="my-2">
                  {t("This queues one message and can start work in the original environment.")}
                </p>
                <p dir="auto" className="whitespace-pre-wrap wrap-anywhere">
                  {draft}
                </p>
              </Dialog>
            )}
          </>
        ) : (
          <p className="text-fg2">{t("Check status after the run finishes to send a follow-up.")}</p>
        ))
      )}
    </>
  );
}
