import type { RoutineCheck } from "@/contracts";
import { t } from "@/i18n";

export const taskReviewOp = "tasks.check_in_ready";

export function isTaskReview(check?: RoutineCheck | null): boolean {
  return check?.op?.trim() === taskReviewOp;
}

export function taskReviewCheck(agent: string): RoutineCheck {
  return { op: taskReviewOp, input: { agent_id: agent }, only_if: "not_empty" };
}

export function taskReviewHint() {
  return t(
    "Review open Work tasks assigned to this agent after 12 hours without changes. Private notes stay out. The check skips a run if the agent is busy and uses AI only when there is work to review. The agent has no tools for this review.",
  );
}
