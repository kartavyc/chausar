import type { Message, Run, ToolPart } from "@/engine";
import { isProviderHelper } from "./provider-help-source";
import type { Step } from "./steps";

const LIVE_STEP_LIMIT = 6;

export function isActivityTool(step: Step): step is ToolPart {
  return step.type === "tool" && !isProviderHelper(step);
}

export function activityTools(steps: readonly Step[]): ToolPart[] {
  // A call's later state replaces its earlier state. Repeated uses of the same tool
  // still have separate call IDs and each counts.
  return [...new Map(steps.filter(isActivityTool).map((step) => [step.call, step])).values()];
}

export function activityWindow(tools: ToolPart[], live: boolean) {
  const earlier = live ? Math.max(0, tools.length - LIVE_STEP_LIMIT) : 0;
  return { earlier, shown: earlier ? tools.slice(earlier) : tools };
}

type Timing = Pick<
  Run,
  "id" | "agent_id" | "workspace_id" | "conversation_id" | "state" | "started_at" | "ended_at"
>;

export function settledRunDuration(message: Message, run?: Timing): number | undefined {
  if (
    !run ||
    run.id !== message.run_id ||
    run.workspace_id !== message.workspace_id ||
    run.conversation_id !== message.conversation_id ||
    message.sender.kind !== "agent" ||
    run.agent_id !== message.sender.agent_id ||
    message.state === "writing" ||
    (message.state === "failed" && run.state === "done") ||
    (message.state === "stopped" && run.state !== "stopped") ||
    run.state === "queued" ||
    run.state === "working" ||
    run.state === "waiting" ||
    run.state === "checking"
  )
    return undefined;
  const { started_at: start, ended_at: end } = run;
  if (start != null && end != null && Number.isFinite(start) && Number.isFinite(end) && end >= start)
    return end - start;
}
