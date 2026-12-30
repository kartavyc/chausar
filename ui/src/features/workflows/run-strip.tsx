/** The run being looked at, above the canvas: how it stands, what it needs, what to do next. */
import { X } from "lucide-react";
import { useState } from "react";
import type { WorkflowRunView } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Dialog,
  Elapsed,
  ErrorNote,
  IconButton,
  StateLabel,
  Time,
  Waiting,
  cost,
  duration,
  toast,
} from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { go, Link } from "@/shell/router";
import { RunResult } from "../workflow-media/run-result";
import { RunOrders, MediaRetryNotice } from "../workflow-media/run-orders";
import { AnotherTrial } from "./another-trial";
import { CurrentRetry, passName } from "./current-retry";
import { handsLine } from "./hands";
import { useNames } from "./names";
import { hasAgentResult, over, useRun } from "./overlay";
import { RunOrigin } from "./run-origin";
import { needsYou, runState, runWords } from "./words";

type Query = Pick<ReturnType<typeof useRun>, "error" | "data">;

export function RunStrip({
  query,
  onClose,
  onStep,
  onFix,
}: {
  query: Query;
  onClose?: () => void;
  onStep: (node: string) => void;
  onFix?: () => void;
}) {
  const r = query.data;
  const names = useNames();
  if (query.error && !r)
    return (
      <div className="border-b border-line px-4 py-2">
        <ErrorNote error={query.error} />
      </div>
    );
  if (!r) return <div className="h-11 border-b border-line" />;
  const wait = r.waits.find(needsYou) ?? r.waits[0];
  const took = r.started_at ? (r.finished_at ?? 0) - r.started_at : 0;
  return (
    <div className="flex min-h-11 flex-wrap items-center gap-x-3 gap-y-1.5 border-b border-line px-4 py-1.5">
      <StateLabel state={runState(r)} words={runWords} />
      <span className="nums min-w-0 flex-1 truncate text-sm text-mute narrow:sr-only">
        {r.mode === "live" && r.hands?.length !== 0 && <>{handsLine(r.hands, names)} · </>}
        <Time at={r.created_at} />
        {r.started_at && (
          <>
            {" · "}
            {r.finished_at ? duration(Math.max(took, 1000)) : <Elapsed since={r.started_at} />}
          </>
        )}
        {r.cost_micros ? ` · ${cost(r.cost_micros)}` : null}
      </span>
      {wait && !over(r.state) && needsYou(wait) && (
        <Button size="sm" kind="primary" onClick={() => onStep(wait.node_id)}>
          {t("See what it needs")}
        </Button>
      )}
      {r.mode === "live" && !!r.steps?.length && <RunOrders key={`orders:${r.id}`} run={r} />}
      {r.state === "done" && r.output != null && <RunOutput key={r.id} run={r} />}
      {over(r.state) ? <AnotherTrial key={`another-trial:${r.id}`} run={r} /> : <Stop id={r.id} />}
      <RunOrigin run={r} names={names} />
      {r.state === "failed" && <Fixes key={`fixes:${r.id}`} run={r} onStep={onStep} onFix={onFix} />}
      {onClose && <IconButton icon={X} size="sm" label={t("Stop looking at this run")} onClick={onClose} />}
    </div>
  );
}
function RunOutput({ run }: { run: WorkflowRunView }) {
  const [open, setOpen] = useState(false);
  const label = run.mode === "dry" ? t("Trial result") : t("Run result");
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        {label}
      </Button>
      {open && (
        <Dialog
          open
          title={label}
          onOpenChange={setOpen}
          about={run.mode === "dry" ? t("A trial can include made-up results. Nothing was sent.") : run.title}
        >
          <ResultContent run={run} />
        </Dialog>
      )}
    </>
  );
}

function ResultContent({ run }: { run: WorkflowRunView }) {
  const check = hasAgentResult(run);
  const access = useRun(check ? run.id : undefined);
  if (check && access.error) return <ErrorNote error={access.error} />;
  const current = check ? access.data : run;
  return current ? <RunResult run={current} /> : <Waiting rows={2} />;
}

function Stop({ id }: { id: string }) {
  const stop = useAction("workflows.run_cancel");
  return (
    <Button size="sm" busy={stop.isPending} onClick={() => stop.mutate({ id })}>
      {t("Stop")}
    </Button>
  );
}

/** Why it stopped, and the ways on that make sense for that reason. */
function Fixes({
  run,
  onStep,
  onFix,
}: {
  run: WorkflowRunView;
  onStep: (node: string) => void;
  onFix?: () => void;
}) {
  const why = useOp(
    "workflows.diagnose",
    { id: run.id },
    { topics: ["runs", "workflow_runs", "workflow_steps", "receipts"] },
  );
  const retry = useAction("workflows.run_retry", {
    quiet: true,
    onSuccess: () => toast(t("Going on from where it stopped.")),
  });
  // A sibling can still be waiting for a receipt after the run has failed.
  // Use the whole run, since the visible pass may be the one that failed.
  const uncertain = run.receipts.find((r) => r.state === "uncertain");
  const wait = run.waits.find((w) => w.kind === "receipt");
  const linked = wait?.key.startsWith("receipt:") ? wait.key.slice("receipt:".length) : undefined;
  // A shared action may have its original receipt in another run. If this
  // run has it, trust its latest state over a wait that is still clearing.
  const receipt =
    uncertain?.id ?? (linked && !run.receipts.some((r) => r.id === linked) ? linked : undefined);
  const pending = !!wait || !!uncertain || run.receipts.some((r) => r.state === "sending");
  const mayRead = useMay("receipts.get");
  const read = useHas("receipts.get") && mayRead && canOpen("receipt");
  const tag = uncertain ? uncertain.step : wait?.node_id;
  const d = pending ? undefined : why.data;
  const has = (kind: string) => d?.fixes.find((f) => f.kind === kind);
  const connect = has("connect");
  const review = has("answer")?.target;
  const attempt = has("open_attempt")?.target;
  const mayReview = useMay("runs.get");
  const canReview = useHas("runs.get") && mayReview && canOpen("run");
  const agent = useOp("runs.get", { id: review ?? "" }, { enabled: Boolean(review && canReview) });
  return (
    <>
      {pending && (
        <div className="flex w-full flex-wrap items-center gap-2 text-sm">
          <span className="min-w-0 flex-1 wrap-anywhere">
            {tag && <span className="font-medium">{passName(run, tag)} · </span>}
            {receipt
              ? read
                ? t("Check this action before continuing the run.")
                : t("Ask the owner to check this action before continuing the run.")
              : t("Wait for the action to finish before continuing the run.")}
          </span>
          {receipt && read && (
            <Button size="sm" kind="primary" onClick={() => openPanel("receipt", receipt)}>
              {t("Check what happened")}
            </Button>
          )}
        </div>
      )}
      {review && canReview && agent.data?.id === review && agent.data.workspace_id === run.workspace_id && (
        <Button size="sm" onClick={() => openPanel("run", review)}>
          {t("Review the agent's work")}
        </Button>
      )}
      {has("retry") && !(run.parent_step_id && run.routine_log?.outcome === "failed") && (
        <Button size="sm" busy={retry.isPending} onClick={() => retry.mutate({ id: run.id })}>
          {t("Go on from there")}
        </Button>
      )}
      {attempt ? (
        <Link
          className="text-sm underline underline-offset-2"
          to={`/workflows/runs/${encodeURIComponent(attempt)}`}
        >
          {t("Open the new attempt")}
        </Link>
      ) : pending ? null : (
        <CurrentRetry key={run.id} run={run} />
      )}
      {connect?.target && (
        <Button
          size="sm"
          onClick={() =>
            canOpen("connector") ? openPanel("connector", connect.target as string) : go("/connections")
          }
        >
          {t("Connect it")}
        </Button>
      )}
      {onFix && has("draft") && (
        <Button size="sm" onClick={onFix}>
          {t("Suggest a fix")}
        </Button>
      )}
      {has("retry") && <MediaRetryNotice run={run} />}
      {retry.error && <ErrorNote error={retry.error} />}
      {why.error && <ErrorNote error={why.error} onRetry={() => void why.refetch()} />}
      {(d || run.error) && (
        <div className="order-last flex w-full items-start gap-2 pb-1">
          <span className="min-w-0 flex-1 text-fg2">
            {said(t(d?.what ?? run.error?.message ?? ""))}
            {d?.fixes[0] && <span className="text-mute"> {said(t(d.fixes[0].text))}</span>}
          </span>
          {d?.node && (
            <button
              type="button"
              className="shrink-0 text-sm text-mute underline-offset-2 hover:underline"
              onClick={() => onStep(d.node?.id ?? "")}
            >
              {t("Show the step")}
            </button>
          )}
        </div>
      )}
    </>
  );
}
