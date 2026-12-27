import { useState } from "react";
import type { Task } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Textarea } from "@/kit";
import { openPanel } from "@/shell/panel";
import { taskSnapshot } from "./review";

/** Keep a person's note on screen if the assignment changes while they type. */
export function Finish({ task, disabled }: { task: Task; disabled: boolean }) {
  const [review, set] = useState<Task>();
  const [text, edit] = useState("");
  const finish = useAction("tasks.update", { onSuccess: () => set(undefined) });
  const changed = review && JSON.stringify(taskSnapshot(review)) !== JSON.stringify(taskSnapshot(task));
  const over = task.state === "failed" || task.state === "done" || task.state === "cancelled";
  return (
    <>
      {!over && (
        <Button
          disabled={disabled}
          onClick={() => {
            set(task);
            edit(task.result ?? "");
          }}
        >
          {t("Mark as done")}
        </Button>
      )}
      {review && (
        <Dialog
          open
          title={t("Mark as done")}
          onOpenChange={(open) => {
            if (!open && !finish.isPending) set(undefined);
          }}
          actions={
            <>
              <Button disabled={finish.isPending} onClick={() => set(undefined)}>
                {t("Cancel")}
              </Button>
              <Button
                kind="primary"
                busy={finish.isPending}
                disabled={disabled || changed || (!!review.result && !text.trim())}
                onClick={() =>
                  finish.mutate({
                    id: review.id,
                    expected: taskSnapshot(review),
                    event: "finish",
                    result: text.trim() || undefined,
                  })
                }
              >
                {t("Mark as done")}
              </Button>
            </>
          }
        >
          <div className="space-y-3 wrap-anywhere">
            <p className="font-semibold">{review.title}</p>
            {review.outcome && (
              <p>
                {t("Done when")} · {review.outcome}
              </p>
            )}
            <Field label={t("Result")}>
              <Textarea
                rows={4}
                value={text}
                onChange={(event) => edit(event.target.value)}
                placeholder={t("What did you finish?")}
              />
            </Field>
            <div className="space-y-2 text-sm text-fg2">
              {review.run_id && (review.state === "working" || review.state === "stuck") && (
                <p>{t("This stops the current attempt. Completed actions stay in place.")}</p>
              )}
              {!!review.waiting_for?.length && <p>{t("Earlier tasks are still unfinished.")}</p>}
              <p>{t("People in this workspace can see the result. Tasks waiting on this one may start.")}</p>
            </div>
            {changed && (
              <p role="alert">{t("The task or team changed. Close this review and choose again.")}</p>
            )}
          </div>
        </Dialog>
      )}
    </>
  );
}

export function Prerequisites({ task }: { task: Task }) {
  const [show, set] = useState(4);
  const waiting = task.waiting_for ?? [];
  if (!waiting.length || task.state === "done" || task.state === "cancelled") return null;
  return (
    <div className="mb-4 rounded-lg bg-inner p-3 text-sm">
      <p>{t("Earlier tasks are still unfinished.")}</p>
      <ul className="mt-1">
        {waiting.slice(0, show).map((id) => (
          <Prerequisite key={id} id={id} />
        ))}
      </ul>
      {waiting.length > show && (
        <Button kind="ghost" onClick={() => set(show + 4)}>
          {t("Show more")}
        </Button>
      )}
    </div>
  );
}

function Prerequisite({ id }: { id: string }) {
  const task = useOp("tasks.get", { id }, { topics: ["runs"] });
  return (
    <li>
      <button
        type="button"
        className="py-1 text-left wrap-anywhere text-link hover:underline"
        onClick={() => openPanel("task", id)}
      >
        {task.data?.title ?? t("View task")}
      </button>
    </li>
  );
}
