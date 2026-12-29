import type { Approval } from "@/contracts";
import { type Run, useOp, useWorkspace } from "@/engine";
import { useWaiting } from "@/features/approvals/waiting";
import { useCan } from "@/shell/role";
import { boardPage, boardTopics, taskNeeds, type TaskNeed } from "./attention-tasks";
import { checkHome } from "./checks";
import { useMovedWaiting } from "@/features/connections/moved";

type Wait = Run["waiting"][number];
/** One with a time goes on by itself. An AI that is away is tried again, so it only needs you without one. */
const needsYou = (w: Wait) =>
  w.kind === "owner" || w.kind === "connection" || (w.kind === "provider" && !w.until);
export type Need =
  | { kind: "approval"; key: string; at: number; approval: Approval }
  | { kind: "wait"; key: string; at: number; run: Run; wait: Wait }
  | TaskNeed;

/** Requests and overdue work, newest first. */
export function useNeedsYou() {
  const can = useCan();
  const me = useOp("people.me", {});
  const { id: ws, state } = useWorkspace();
  const approvals = useWaiting();
  const pending = can("approvals.list") ? approvals.list.filter((a) => a.workspace_id === ws) : [];
  const approvalCount = pending.filter((a) => a.state === "pending").length;
  const runs = useOp(
    "runs.list",
    { state: "waiting", limit: 50 },
    { enabled: can("runs.list"), topics: ["messages", "approvals"] },
  );
  const board = { enabled: state === "active" && can("tasks.board"), topics: boardTopics };
  const stuck = useOp("tasks.board", { focus: "needs_help" }, board);
  const overdue = useOp("tasks.board", { focus: "overdue" }, { ...board, every: 60_000 });
  // Workflow questions share the queue, but have their own answer forms.
  const questions = useOp(
    "workflows.questions",
    {},
    { topics: ["workflow_runs", "workflow_steps"], enabled: can("workflows.questions") },
  );
  const waits = runs.isEnabled ? (runs.data?.filter((r) => r.workspace_id === ws) ?? []) : [];
  const help = boardPage(stuck);
  const late = boardPage(overdue);
  const tasks = taskNeeds(ws, help?.tasks, late?.tasks);
  const list: Need[] = [
    ...pending.map((a) => ({ kind: "approval" as const, key: a.id, at: a.created_at, approval: a })),
    // An approval has its own card, and waiting for a teammate or a time is nothing to act on.
    ...waits.flatMap((run) =>
      run.waiting
        .filter(needsYou)
        .map((wait) => ({ kind: "wait" as const, key: wait.id, at: wait.created_at, run, wait })),
    ),
    ...tasks,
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
  // Desktop notifications announce new requests. A failed deadline check
  // must not suppress a new question during an outage.
  const cardChecks = [me, ...(can("approvals.list") ? [approvals.query] : []), runs, stuck];
  const checks = [...cardChecks, overdue, questions, skills, jobs, moved.query];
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
    taskIds: new Set(tasks.map((n) => n.key)),
    moreTasks: !!help?.more,
    moreOverdue: !!late?.more,
    checks,
    ready: checkHome(checks).ready,
    cardsReady: checkHome(cardChecks).ready,
  };
}
