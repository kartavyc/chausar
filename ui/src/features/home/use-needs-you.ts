import type { Approval } from "@/contracts";
import { type Run, type Task, useOp, useWorkspace } from "@/engine";
import { useWaiting } from "@/features/approvals/waiting";
import { useCan } from "@/shell/role";
import { checkHome } from "./checks";
import { useMovedWaiting } from "@/features/connections/moved";

type Wait = Run["waiting"][number];
/** One with a time goes on by itself. An AI that is away is tried again, so it only needs you without one. */
const needsYou = (w: Wait) =>
  w.kind === "owner" || w.kind === "connection" || (w.kind === "provider" && !w.until);
export type Need =
  | { kind: "approval"; key: string; at: number; approval: Approval }
  | { kind: "wait"; key: string; at: number; run: Run; wait: Wait }
  | { kind: "stuck"; key: string; at: number; task: Task };

/** Everything that cannot go on without the person, newest first. */
export function useNeedsYou() {
  const can = useCan();
  const me = useOp("people.me", {});
  const ws = useWorkspace().id;
  const approvals = useWaiting();
  const pending = can("approvals.list") ? approvals.list.filter((a) => a.workspace_id === ws) : [];
  const approvalCount = pending.filter((a) => a.state === "pending").length;
  const runs = useOp(
    "runs.list",
    { state: "waiting", limit: 50 },
    { enabled: can("runs.list"), topics: ["messages", "approvals"] },
  );
  const stuck = useOp(
    "tasks.board",
    { focus: "needs_help" },
    { enabled: can("tasks.board"), topics: ["runs"] },
  );
  // Workflow questions share the queue, but have their own answer forms.
  const questions = useOp(
    "workflows.questions",
    {},
    { topics: ["workflow_runs", "workflow_steps"], enabled: can("workflows.questions") },
  );
  const waits = runs.isEnabled ? (runs.data?.filter((r) => r.workspace_id === ws) ?? []) : [];
  const tasks = stuck.isEnabled ? (stuck.data?.tasks.filter((task) => task.workspace_id === ws) ?? []) : [];
  const list: Need[] = [
    ...pending.map((a) => ({ kind: "approval" as const, key: a.id, at: a.created_at, approval: a })),
    // An approval has its own card, and waiting for a teammate or a time is nothing to act on.
    ...waits.flatMap((run) =>
      run.waiting
        .filter(needsYou)
        .map((wait) => ({ kind: "wait" as const, key: wait.id, at: wait.created_at, run, wait })),
    ),
    ...tasks.map((task) => ({
      kind: "stuck" as const,
      key: task.id,
      at: task.updated_at,
      task,
    })),
  ];
  // A skill an agent proposed waits for the owner's yes (SkillProposals draws them).
  const skills = useOp(
    "skills.list",
    {},
    { enabled: can("skills.list"), topics: ["skills", "skill_versions"] },
  );
  const proposed = skills.isEnabled ? (skills.data ?? []).filter((s) => s.proposed).length : 0;
  // Background work that stopped for good waits for a try again or a drop (BackgroundTrouble).
  const jobs = useOp("jobs.list", {}, { enabled: can("jobs.list") });
  const stopped = jobs.isEnabled
    ? (jobs.data?.filter((j) => j.workspace_id === ws && j.kind !== "agents.run" && j.state === "failed")
        .length ?? 0)
    : 0;
  // A record an agent or workflow moved to another client, and a message refused for it (MovedList).
  const moved = useMovedWaiting();
  // Desktop notifications announce only the cards in list. Waiting for unrelated
  // background requests there could suppress a new question during an outage.
  const cardChecks = [me, ...(can("approvals.list") ? [approvals.query] : []), runs, stuck];
  const checks = [...cardChecks, questions, skills, jobs, moved.query];
  const asked = questions.isEnabled ? (questions.data ?? []) : [];
  const relocated = moved.query.isEnabled ? moved.list : [];
  return {
    /** Conversations with something in them that only the person can move. */
    conversations: new Set(
      waits
        .filter((r) => r.waiting.some((w) => w.kind === "approval" || needsYou(w)))
        .map((r) => r.conversation_id),
    ),
    list: list.toSorted((a, b) => b.at - a.at),
    count:
      list.length - pending.length + approvalCount + asked.length + proposed + stopped + relocated.length,
    asked,
    relocated,
    proposed,
    stopped,
    approvalCount,
    moreTasks: stuck.isEnabled && !!stuck.data?.more,
    checks,
    ready: checkHome(checks).ready,
    cardsReady: checkHome(cardChecks).ready,
  };
}
