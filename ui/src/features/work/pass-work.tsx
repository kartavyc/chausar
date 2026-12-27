import { useEffect, useState } from "react";
import type { Agent, HandoffOptions, Task, TaskHandoff } from "@/contracts";
import { asError, type EngineError, useAction, useCall, useOp, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Textarea, Time, Waiting, date } from "@/kit";
import { openPanel } from "@/shell/panel";
import { sensitive } from "./notebook";

type Props = {
  task: Task;
  review: TaskHandoff;
  currentName: string;
  next?: Agent;
  changed: boolean;
  close: () => void;
};

export function PassWork({ task, review, currentName, next, changed, close }: Props) {
  const ws = useWorkspace();
  const call = useCall();
  const [choices, set] = useState<HandoffOptions>();
  const [error, fail] = useState<EngineError>();
  const [title, name] = useState("");
  const [note, write] = useState("");
  const [selected, choose] = useState<string>();
  const [preview, show] = useState(false);
  const send = useAction("tasks.handoff", { quiet: true });
  const follow = review.expected_state === "done";
  const pending = send.isPending;
  const target = review.agent_id;
  const providers = useOp(
    "providers.list",
    {},
    { enabled: Boolean(next?.provider_id), topics: ["providers"] },
  );
  const provider = providers.data?.find((entry) => entry.id === next?.provider_id);
  const configuredAi = provider && [provider.name, next?.model].filter(Boolean).join(" · ");
  const stale = changed || !next || task.workspace_id !== ws.id || send.error?.code === "conflict";
  // Freeze the exact excerpts on screen. A fresh read in the write transaction
  // catches a removed source or an edited task, including another window.
  useEffect(() => {
    if (!target || stale) return;
    const request = new AbortController();
    call("tasks.handoff_options", { id: review.id, agent_id: target }, request.signal)
      .then((out) => {
        if (!request.signal.aborted) set(out);
      })
      .catch((e) => {
        if (!request.signal.aborted) fail(asError(e));
      });
    return () => request.abort();
  }, [call, review.id, target, stale]);

  const heading = title.trim().replace(/\s+/g, " ");
  const instructions = note.trim();
  const quote = choices?.results.find((x) => x.run_id === selected);
  const unsafe = sensitive(heading + "\n" + instructions);
  const disabled = stale || pending || !choices || unsafe || (follow && !heading) || (!!selected && !quote);
  const confirm = () => {
    if (disabled || !choices) return;
    if (!preview && (follow || instructions)) {
      show(true);
      return;
    }
    send.mutate(
      {
        ...review,
        details: {
          revision: choices.revision,
          follow_up_title: follow ? heading : undefined,
          instructions,
          result_run: selected,
        },
      },
      {
        onSuccess: (out) => {
          close();
          if (follow) openPanel("task", out.id);
        },
      },
    );
  };
  const stopping = !!task.run_id && (task.state === "working" || task.state === "stuck");
  const label =
    !preview && (follow || instructions)
      ? t("Preview")
      : follow
        ? t("Start follow-up")
        : stopping
          ? t("Stop and reassign")
          : t("Reassign task");
  const agent = agentName(next);
  return (
    <Dialog
      open
      title={follow ? t("Start a follow-up") : t("Change who does this task")}
      onOpenChange={(open) => {
        if (!open && !pending) close();
      }}
      actions={
        <>
          <Button disabled={pending} onClick={() => (preview && !stale ? show(false) : close())}>
            {preview && !stale ? t("Edit") : t("Cancel")}
          </Button>
          <Button disabled={disabled} busy={pending} kind="primary" onClick={confirm}>
            {label}
          </Button>
        </>
      }
    >
      {stale ? (
        <p role="alert">{t("The task or team changed. Close this review and choose again.")}</p>
      ) : error ? (
        <ErrorNote error={error} />
      ) : !choices ? (
        <Waiting rows={3} />
      ) : (
        <div className="space-y-4 wrap-anywhere">
          <div className="space-y-1">
            <p className="font-semibold">
              {follow ? t("For {agent}", { agent }) : currentName + " → " + agent}
            </p>
            <p className="text-sm text-fg2">
              {ws.name} · {task.title}
            </p>
            {configuredAi && (
              <p className="text-sm text-fg2">{t("Configured AI · {ai}", { ai: configuredAi })}</p>
            )}
            {follow ? (
              <p className="text-sm text-fg2">
                {t("The original stays complete. People with access to Work can see the new task.")}
              </p>
            ) : (
              <div className="space-y-1 text-sm">
                {task.brief && <p className="whitespace-pre-wrap">{task.brief}</p>}
                {task.outcome && (
                  <p>
                    {t("Done when")} · {task.outcome}
                  </p>
                )}
                {task.criteria.length > 0 && (
                  <ul className="list-disc pl-5">
                    {task.criteria.map((c, i) => (
                      <li key={i}>{c.text}</li>
                    ))}
                  </ul>
                )}
                {task.due_at && <p>{t("Due {day}", { day: date(task.due_at) })}</p>}
                {task.depends_on.length > 0 && (
                  <p>{t("Results from required tasks still go with the brief.")}</p>
                )}
                {stopping && (
                  <p className="text-fg2">
                    {t("This stops the current attempt. Completed actions stay in place.")}
                  </p>
                )}
              </div>
            )}
          </div>
          {preview ? (
            <div className="space-y-1.5 rounded-lg bg-inner p-3">
              <p className="text-xs font-medium text-fg2">{t("Your instructions for {agent}", { agent })}</p>
              {follow && <p className="font-medium">{heading}</p>}
              {instructions && <p className="whitespace-pre-wrap">{instructions}</p>}
            </div>
          ) : (
            <>
              {follow && (
                <Field label={t("New task")}>
                  <Input
                    value={title}
                    onChange={(e) => name(e.target.value)}
                    maxLength={140}
                    autoComplete="off"
                    placeholder={t("What should {agent} do next?", { agent })}
                  />
                </Field>
              )}
              <Field label={t("Directions for this attempt (optional)")}>
                <Textarea
                  value={note}
                  onChange={(e) => write(e.target.value)}
                  maxLength={1200}
                  placeholder={t("What should stay the same or change?")}
                  rows={3}
                  autoComplete="off"
                />
              </Field>
              {unsafe && (
                <p role="alert" className="text-sm text-fail">
                  {t("Remove passwords, keys or codes before saving.")}
                </p>
              )}
            </>
          )}
          {choices.results.length > 0 && (!preview || quote) && (
            <div className="space-y-2">
              {!preview && choices.results.length > 1 && (
                <p className="text-sm text-fg2">{t("Choose up to one earlier result.")}</p>
              )}
              {choices.results
                .filter((result) => !preview || result === quote)
                .map((result) => {
                  const author = agentName({ name: result.agent_name });
                  const include = selected === result.run_id;
                  return (
                    <div
                      className="space-y-1.5 rounded-lg border border-line p-3 text-sm"
                      key={result.run_id}
                    >
                      {preview ? (
                        <p className="font-medium">{t("Quote from {agent}", { agent: author })}</p>
                      ) : (
                        <Checkbox
                          checked={include}
                          label={t("Include result from {agent}", { agent: author })}
                          onChange={(yes) => choose(yes ? result.run_id : undefined)}
                        />
                      )}
                      <div className="text-xs text-fg2">
                        <Time at={result.at} clock />
                        {result.shortened && <> · {t("First 1,200 characters")}</>}
                      </div>
                      <blockquote className="max-h-48 overflow-auto whitespace-pre-wrap border-l-2 border-line pl-2.5">
                        {result.excerpt}
                      </blockquote>
                    </div>
                  );
                })}
            </div>
          )}
          <p className="text-xs text-fg2">
            {quote
              ? t("The quote is for reference. No chats or files are attached.")
              : t("No earlier attempts, chats or files are attached.")}
          </p>
          {send.error && <ErrorNote error={send.error} />}
        </div>
      )}
    </Dialog>
  );
}
