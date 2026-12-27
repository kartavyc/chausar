import { useState } from "react";
import type { Agent, Task, TaskHandoff } from "@/contracts";
import { useAction, useHas } from "@/engine";
import { useOwner } from "@/shell/role";
import { PassWork } from "./pass-work";
import { taskReview, useTaskTeam } from "./review";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Dialog, Field, Select, date } from "@/kit";
import { AgentFinder } from "./agent-finder";

export function Handoff({ task, disabled }: { task: Task; disabled: boolean }) {
  const [review, set] = useState<TaskHandoff>();
  const change = useAction("tasks.handoff", { onSuccess: () => set(undefined) });
  const canPass = useHas("tasks.handoff_options") && !!task.id;
  const owner = useOwner();
  const { available, current, room } = useTaskTeam(task);
  const next = available.find((a) => a.id === review?.agent_id);
  const changed = !!review && JSON.stringify(taskReview(task, next)) !== JSON.stringify(review);
  const pending = disabled || change.isPending;
  const waiting = task.state === "waiting" || !!task.waiting_for?.length;
  const stopping = !!task.run_id && (task.state === "working" || task.state === "stuck");
  const checklist = !!room && !task.agent_id && task.origin.startsWith("checklist:");
  const choose = (a?: Agent) => {
    if ((a?.id ?? "") === (task.agent_id ?? "") || pending) return;
    const decision = taskReview(task, a);
    if (task.agent_id || stopping || checklist) set(decision);
    else change.mutate(decision);
  };
  const agentLabel = task.responsibility?.person_key ? t("AI agent") : t("Who");
  const currentName = task.agent_id ? agentName(current) : t("Nobody yet");
  const followUp = task.state === "done";
  const offer =
    canPass &&
    owner &&
    !!review?.agent_id &&
    !!review.expected_agent &&
    review.expected_state !== "waiting" &&
    !waiting &&
    !checklist;
  if (disabled || followUp || task.state === "cancelled")
    return (
      <div className="mb-4 space-y-3">
        <p className="text-sm text-fg2">
          {agentLabel} · {currentName}
        </p>
        {followUp && owner && canPass && !disabled && available.length > 0 && (
          <Field label={t("Start a follow-up")}>
            <Select
              label={t("Start a follow-up")}
              value={undefined}
              placeholder={t("Choose an agent")}
              onChange={(id) => {
                const to = available.find((a) => a.id === id);
                if (to) set(taskReview(task, to));
              }}
              options={available.map((a) => ({ value: a.id, label: agentName(a) }))}
            />
          </Field>
        )}
        {review && owner && canPass && (
          <PassWork
            task={task}
            review={review}
            next={next}
            changed={changed}
            currentName={currentName}
            close={() => set(undefined)}
          />
        )}
      </div>
    );
  return (
    <div className="mb-4 space-y-3">
      <Field label={agentLabel}>
        <Select
          label={agentLabel}
          disabled={pending || !!review}
          value={task.agent_id ?? "nobody"}
          onChange={(id) => {
            const selected = available.find((a) => a.id === id);
            if (id === "nobody") choose();
            else if (selected) choose(selected);
          }}
          options={[
            ...(task.agent_id && !available.some((a) => a.id === task.agent_id)
              ? [{ value: task.agent_id, label: currentName }]
              : []),
            ...available.map((a) => ({ value: a.id, label: agentName(a) })),
            { value: "nobody", label: t("Nobody yet") },
          ]}
        />
      </Field>
      {!task.agent_id && (
        <p className="text-xs text-fg2">
          {waiting
            ? t("The agent waits for earlier tasks to finish.")
            : checklist
              ? t("Choose an agent to review the handoff before starting.")
              : t("Choosing an agent starts the task.")}
        </p>
      )}
      <AgentFinder
        team={available}
        disabled={pending || !!review}
        draft={{
          title: task.title,
          brief: task.brief,
          outcome: [task.outcome, ...task.criteria.map((c) => c.text)].filter(Boolean).join("\n"),
          conversation_id: room,
        }}
        current={task.agent_id ?? undefined}
        select={choose}
      />
      {review && offer ? (
        <PassWork
          task={task}
          review={review}
          next={next}
          changed={changed}
          currentName={currentName}
          close={() => set(undefined)}
        />
      ) : (
        review && (
          <Dialog
            open
            title={checklist ? t("Review handoff") : t("Change who does this task")}
            onOpenChange={(o) => {
              if (!o && !pending) set(undefined);
            }}
            actions={
              <>
                <Button disabled={pending} onClick={() => set(undefined)}>
                  {t("Cancel")}
                </Button>
                <Button
                  disabled={pending || changed}
                  busy={change.isPending}
                  kind="primary"
                  onClick={() => change.mutate(review)}
                >
                  {checklist
                    ? waiting
                      ? t("Assign task")
                      : t("Start task")
                    : stopping
                      ? next
                        ? t("Stop and reassign")
                        : t("Stop and unassign")
                      : next
                        ? t("Reassign task")
                        : t("Unassign task")}
                </Button>
              </>
            }
          >
            {changed ? (
              <p role="alert">{t("The task or team changed. Close this review and choose again.")}</p>
            ) : (
              <div className="space-y-3 wrap-anywhere">
                <p className="font-semibold">{task.title}</p>
                <p>
                  {currentName} → {next ? agentName(next) : t("Nobody yet")}
                </p>
                {task.brief && <p className="whitespace-pre-wrap text-sm">{task.brief}</p>}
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
                <div className="rounded-lg bg-inner p-3 text-sm">
                  {stopping && <p>{t("This stops the current attempt. Completed actions stay in place.")}</p>}
                  <p>
                    {next
                      ? waiting
                        ? t("The agent waits for earlier tasks to finish.")
                        : t("{agent} starts a fresh attempt with this brief.", { agent: agentName(next) })
                      : t("The task stays on the board until someone takes it.")}
                  </p>
                </div>
              </div>
            )}
          </Dialog>
        )
      )}
    </div>
  );
}
