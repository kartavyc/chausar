import type { WorkflowRunView } from "@/contracts";
import { useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Code } from "@/kit";
import { useOwner } from "@/shell/role";
import { sameValue } from "../workflows/drafts";
import { Fold } from "../workflows/fold";
import { isMediaStep, mediaCall, QuoteResult, recordedQuote } from "./result";
import { lookupReference, OrderResult, orderReference } from "./run-orders";

// A run returns its last step's output, or a map of outputs for parallel
// branches. Never infer a media order from the shape of arbitrary JSON.
function mediaOutputs(run: WorkflowRunView) {
  const steps = run.steps.filter((s) => s.run_id === run.id && !s.iter && s.ports.length);
  if (steps.some((s) => s.kind === "end")) return;
  const parents = new Set(run.definition.edges?.map((e) => e.from));
  const leaves = steps.filter((s) => s.kind !== "trigger" && !parents.has(s.node_id));
  const output = run.output as Record<string, unknown> | undefined;
  const media = leaves.filter((s) => {
    if (!isMediaStep(run, s)) return false;
    const value = leaves.length === 1 ? output : output?.[s.node_id];
    return value != null && (s.shortened || sameValue(s.output, value));
  });
  if (!media.length) return;
  const keys = new Set(media.map((s) => s.node_id));
  const remaining = leaves.length > 1 && output ? Object.entries(output).filter(([id]) => !keys.has(id)) : [];
  return { media, remaining };
}

export function RunResult({ run }: { run: WorkflowRunView }) {
  const owner = useOwner();
  const workspace = useWorkspace();
  const matched = mediaOutputs(run);
  if (!matched) return <Code value={run.output} tall />;
  const { media, remaining } = matched;
  const live = run.mode === "live" && workspace.id === run.workspace_id;
  return (
    <div className="space-y-4">
      {media.map((step) => {
        const order = live && owner && (orderReference(step) ?? lookupReference(step));
        return (
          <section key={step.id}>
            {(media.length > 1 || remaining.length > 0) && (
              <h3 className="font-medium">
                {run.definition.nodes?.find((n) => n.id === step.node_id)?.title || step.node_id}
              </h3>
            )}
            {order ? (
              <OrderResult order={order} input={mediaCall(step)?.input} />
            ) : live && recordedQuote(step) ? (
              <QuoteResult step={step} credits={!!owner} />
            ) : (
              live && <p>{step.pinned ? t("from an earlier run") : t("The saved result is unavailable.")}</p>
            )}
          </section>
        );
      })}
      {remaining.length > 0 && <Code value={Object.fromEntries(remaining)} tall />}
      <Fold title={t("Technical details")}>
        <Code value={run.output} tall />
      </Fold>
    </div>
  );
}
