import { useState } from "react";
import type { WorkflowChange, WorkflowCurrentRetryReview, WorkflowRunView } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { locale, t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import { go, Link } from "@/shell/router";
import { MediaRetryNotice } from "../workflow-media/run-orders";
import { Changes } from "./changes";
import { kindNames } from "./words";

type Review = Extract<WorkflowCurrentRetryReview, { status: "ready" }>;

export function CurrentRetry({ run }: { run: WorkflowRunView }) {
  if (
    !run.workflow_id ||
    run.version == null ||
    run.mode !== "live" ||
    run.parent_step_id ||
    !run.error?.node_id
  )
    return null;
  return <Offer id={run.workflow_id} run={run} />;
}

function Offer({ id, run }: { id: string; run: WorkflowRunView }) {
  const ws = useWorkspace();
  const owner = useOwner();
  const available = useHasAll(["workflows.get", "workflows.run_retry_review", "workflows.run_retry_current"]);
  const enabled = available && owner === true && ws.id === run.workspace_id;
  const current = useOp("workflows.get", { id }, { enabled, topics: ["workflows"] });
  const [open, setOpen] = useState(false);
  const version = current.data?.live_version;
  const canReview =
    current.data?.id === id && current.data.state === "live" && version && version !== run.version;
  if (!enabled) return null;
  return (
    <>
      {canReview && (
        <Button size="sm" onClick={() => setOpen(true)}>
          {t("Retry with published settings")}
        </Button>
      )}
      {open && <RetryDialog run={run} close={() => setOpen(false)} />}
    </>
  );
}

function RetryDialog({ run, close }: { run: WorkflowRunView; close: () => void }) {
  const q = useOp(
    "workflows.run_retry_review",
    { id: run.id },
    { topics: ["workflows", "workflow_runs", "workflow_steps", "receipts", "approvals"] },
  );
  const retry = useAction("workflows.run_retry_current", {
    quiet: true,
    onSuccess: (attempt) => go(`/workflows/runs/${encodeURIComponent(attempt.id)}`),
  });
  const [review, setReview] = useState<Review>();
  const current = q.data;
  if (!review && q.isSuccess && current?.status === "ready") setReview(current);
  const ready =
    !!review &&
    q.isSuccess &&
    !q.isFetching &&
    current?.status === "ready" &&
    current.fingerprint === review.fingerprint;
  const already = current?.status === "started" ? current.run_id : undefined;
  function start() {
    if (!review || !ready || retry.isPending) return;
    retry.mutate({ id: run.id, fingerprint: review.fingerprint });
  }
  return (
    <Dialog
      open
      title={t("Retry with published settings")}
      about={t(
        "Continue this work in a separate live attempt with the earlier inputs. Unfinished steps can make real changes under the workflow’s usual permissions.",
      )}
      onOpenChange={(open) => !open && !retry.isPending && close()}
      actions={
        <>
          <Button disabled={retry.isPending} onClick={close}>
            {t("Close")}
          </Button>
          {review && !already && (
            <Button kind="primary" disabled={!ready} busy={retry.isPending} onClick={start}>
              {t("Start new attempt")}
            </Button>
          )}
        </>
      }
    >
      {already ? (
        <Link className="underline underline-offset-2" to={`/workflows/runs/${encodeURIComponent(already)}`}>
          {t("Open the new attempt")}
        </Link>
      ) : review ? (
        <>
          <RetryReview review={review} run={run} />
          {!ready && !q.isFetching && !q.error && (
            <p role="alert">{t("The review changed. Close this window and review the current settings.")}</p>
          )}
        </>
      ) : (
        !q.error && <Waiting rows={3} />
      )}
      {q.error && <ErrorNote error={q.error} />}
      {retry.error && <ErrorNote error={retry.error} />}
    </Dialog>
  );
}

export function passName(run: WorkflowRunView, tag: string) {
  const nodes = run.definition.nodes ?? [];
  const name = (id: string) => {
    const node = nodes.find((n) => n.id === id);
    return node?.title?.trim() || (node ? t(kindNames[node.kind]) : id);
  };
  const [id = tag, iter, extra] = tag.split("@");
  if (!id || extra !== undefined) return tag;
  const step = name(id);
  if (iter === undefined) return step;

  const path = iter.split("/");
  const passes: string[] = [];
  for (const part of path) {
    const match = part.match(/^([a-z][a-z0-9_]*):(\d+)$/);
    const loopId = match?.[1];
    const n = Number(match?.[2]) + 1;
    if (!loopId || !Number.isSafeInteger(n)) return tag;
    if (path.length === 1) return t("{step} (pass {n})", { step, n });
    const loop = nodes.find((node) => node.id === loopId && node.kind === "each")?.title?.trim() || loopId;
    passes.push(t("pass {n} of {loop}", { n, loop }));
  }
  return t("{step} ({passes})", { step, passes: new Intl.ListFormat(locale()).format(passes) });
}
export function RetryReview({ review, run }: { review: Review; run: WorkflowRunView }) {
  const nodes = run.definition.nodes ?? [];
  function describe(change: WorkflowChange) {
    const setting = (change.field ?? "").replace(/^(config|settings)\./, "");
    return change.node
      ? t("Changed {setting} in {step}", { setting, step: passName(run, change.node) })
      : t("Changed workflow setting {setting}", { setting });
  }
  return (
    <div className="flex flex-col gap-3">
      <div className="rounded-lg border border-line bg-surface p-3">
        <div className="font-medium">{t("Published version {v}", { v: review.version })}</div>
        <p className="text-sm text-fg2">{t("Earlier run used version {v}", { v: review.from_version })}</p>
        <p className="mt-1 text-sm">
          {t("Failed step · {step}", { step: passName(run, review.failed_step) })}
        </p>
      </div>
      <MediaRetryNotice run={run} separate />
      {review.kept_steps.length > 0 && (
        <section>
          <h3 className="font-medium">{t("Completed results to carry forward")}</h3>
          <ul className="list-disc pl-5 text-sm text-fg2">
            {review.kept_steps.map((step) => {
              const [id] = step.split("@");
              const tool = nodes.find((n) => n.id === id && n.kind === "tool")?.config?.tool;
              return (
                <li key={step}>
                  {passName(run, step)}
                  {typeof tool === "string" && <span className="text-mute"> · {tool}</span>}
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <section>
        <h3 className="font-medium">{t("Published changes")}</h3>
        <Changes list={review.changes} describe={describe} showDetails />
      </section>
    </div>
  );
}
