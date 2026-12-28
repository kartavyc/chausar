/** The run being looked at, above the canvas: how it stands, what it needs, what to do next. */
import { X } from "lucide-react";
import type { Load } from "@/kit";
import type { ComponentProps } from "react";
import type { WorkflowRunView } from "@/contracts";
import { useAction, useCall, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Elapsed,
  ErrorNote,
  IconButton,
  StateLabel,
  Time,
  cost,
  duration,
  toast,
  toastError,
} from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { go, Link } from "@/shell/router";
import { AnotherTrial } from "./another-trial";
import { CurrentRetry } from "./current-retry";
import { handsLine } from "./hands";
import { useNames } from "./names";
import { over } from "./overlay";
import { RunOrigin } from "./run-origin";
import { causeWords, needsYou, runState, runWords } from "./words";

type Query = ComponentProps<typeof Load<WorkflowRunView>>["query"];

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
        {r.mode === "dry"
          ? t("Trial. Nothing is sent.")
          : r.hands?.length === 0
            ? causeWords(r.cause)
            : handsLine(r.hands, names)}{" "}
        · <Time at={r.created_at} />
        {r.started_at && (
          <>
            {" · "}
            {r.finished_at ? duration(Math.max(took, 1000)) : <Elapsed since={r.started_at} />}
          </>
        )}
        {r.cost_micros ? ` · ${cost(r.cost_micros)}` : null}
      </span>
      {wait && r.state === "waiting" && needsYou(wait) && (
        <Button size="sm" kind="primary" onClick={() => onStep(wait.node_id)}>
          {t("See what it needs")}
        </Button>
      )}
      {over(r.state) ? <AnotherTrial key={r.id} run={r} /> : <Stop id={r.id} />}
      <RunOrigin run={r} names={names} />
      {r.state === "failed" && <Fixes run={r} onStep={onStep} onFix={onFix} />}
      {onClose && <IconButton icon={X} size="sm" label={t("Stop looking at this run")} onClick={onClose} />}
    </div>
  );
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
    { topics: ["runs", "workflow_runs", "workflow_steps"] },
  );
  const call = useCall();
  const d = why.data;
  const has = (kind: string) => d?.fixes.find((f) => f.kind === kind);
  const connect = has("connect");
  const review = has("answer")?.target;
  const attempt = has("open_attempt")?.target;
  const mayReview = useMay("runs.get");
  const canReview = useHas("runs.get") && mayReview && canOpen("run");
  const agent = useOp("runs.get", { id: review ?? "" }, { enabled: Boolean(review && canReview) });
  return (
    <>
      {review && canReview && agent.data?.id === review && agent.data.workspace_id === run.workspace_id && (
        <Button size="sm" onClick={() => openPanel("run", review)}>
          {t("Review the agent's work")}
        </Button>
      )}
      {has("retry") && !(run.parent_step_id && run.routine_log?.outcome === "failed") && (
        <Button
          size="sm"
          onClick={() =>
            void call("workflows.run_retry", { id: run.id }).then(
              () => toast(t("Going on from where it stopped.")),
              toastError,
            )
          }
        >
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
      ) : (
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
