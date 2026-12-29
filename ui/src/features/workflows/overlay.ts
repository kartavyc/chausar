/** What a run says about each step, for drawing on the canvas, in the list and beside a step. */
import { useMemo } from "react";
import type { WorkflowRunView, WorkflowStepView } from "@/contracts";
import { type Output, useOp } from "@/engine";
import { useCheckingPrivateAccess } from "@/features/chat/member-memory";
import { type Def, portOf } from "./model";
import { needsYou } from "./words";

export type RunLook = {
  run: WorkflowRunView;
  steps: Map<string, WorkflowStepView>;
  /** Lines it has gone down, and the ones leading to a step that is being worked on. */
  went: Set<string>;
  live: Set<string>;
};

export const over = (state: string) => state === "done" || state === "failed" || state === "cancelled";
export const busy = (s: WorkflowStepView | undefined) =>
  s?.state === "running" ||
  s?.state === "ready" ||
  (s?.state === "waiting" && !!s.wait && ["agent", "workflow", "loop"].includes(s.wait.kind));
export const asks = (s: WorkflowStepView | undefined) =>
  s?.state === "waiting" && !!s.wait && needsYou(s.wait);

export function look(run: WorkflowRunView, def: Def): RunLook {
  // The engine sends the round to show for each loop, so there is one row per step.
  const steps = new Map(run.steps.map((s) => [s.node_id, s]));
  const went = new Set<string>();
  const live = new Set<string>();
  for (const e of def.edges) {
    const from = steps.get(e.from);
    const to = steps.get(e.to);
    const id = `${e.from}:${portOf(e)}>${e.to}`;
    const left = from?.ports.includes(portOf(e)) || (from?.kind === "each" && portOf(e) === "item" && to);
    if (!left) continue;
    went.add(id);
    if (to && (busy(to) || asks(to)) && run.state !== "failed") live.add(id);
  }
  return { run, steps, went, live };
}

export function useRun(id: string | null | undefined, iter?: string, keep = false) {
  const query = useOp(
    "workflows.run_get",
    { id: id ?? "", iter },
    {
      enabled: Boolean(id),
      topics: [
        "workflow_runs",
        "workflow_steps",
        "receipts",
        "routines",
        "runs",
        "conversations",
        "devices",
        "agents",
      ],
      keep,
    },
  );
  // A change of audience can itself be hidden from this device. Recheck when a
  // run or result opens, and never render the previous response after a refusal.
  const privateResult = !!id && hasAgentResult(query.data);
  const checking = useCheckingPrivateAccess(privateResult && !query.isPlaceholderData, query);
  return {
    data: privateResult && (checking || query.error) ? undefined : query.data,
    error: query.error,
    isPlaceholderData: query.isPlaceholderData,
    refetch: query.refetch,
  };
}

export function hasAgentResult(run?: WorkflowRunView) {
  return !!run?.steps.some((step) => step.kind === "agent" && step.output != null);
}

export function useLook(
  run: Output<"workflows.run_get"> | undefined,
  def: Def | undefined,
): RunLook | undefined {
  return useMemo(() => (run && def ? look(run, def) : undefined), [run, def]);
}
