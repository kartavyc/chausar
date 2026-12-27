import type { Approval } from "@/contracts";
import { type Run, type Task, useHas, useOp } from "@/engine";
import { useWaiting } from "@/features/approvals/waiting";
import { useBackground } from "@/features/activity/background";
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
  const approvals = useWaiting();
  const runs = useOp("runs.list", { state: "waiting", limit: 50 }, { topics: ["messages", "approvals"] });
  const stuck = useOp("tasks.board", { focus: "needs_help" }, { topics: ["runs"] });
  // A workflow's question has its own cards (OpenQuestions), under the same heading and count.
  const asks = useHas("workflows.questions");
  const questions = useOp(
    "workflows.questions",
    {},
    { topics: ["workflow_runs", "workflow_steps"], enabled: asks },
  );
  const list: Need[] = [
    ...approvals.list.map((a) => ({ kind: "approval" as const, key: a.id, at: a.created_at, approval: a })),
    // An approval has its own card, and waiting for a teammate or a time is nothing to act on.
    ...(runs.data ?? []).flatMap((run) =>
      run.waiting
        .filter(needsYou)
        .map((wait) => ({ kind: "wait" as const, key: wait.id, at: wait.created_at, run, wait })),
    ),
    ...(stuck.data?.tasks ?? []).map((task) => ({
      kind: "stuck" as const,
      key: task.id,
      at: task.updated_at,
      task,
    })),
  ];
  // A skill an agent proposed waits for the owner's yes (SkillProposals draws them).
  const skills = useOp("skills.list", {}, { topics: ["skills", "skill_versions"] });
  const proposed = (skills.data ?? []).filter((s) => s.proposed).length;
  // Background work that stopped for good waits for a try again or a drop (BackgroundTrouble).
  const stopped = useBackground().failed.length;
  // A record an agent or workflow moved to another client, and a message refused for it (MovedList).
  const moved = useMovedWaiting().list.length;
  return {
    /** Conversations with something in them that only the person can move. */
    conversations: new Set(
      (runs.data ?? [])
        .filter((r) => r.waiting.some((w) => w.kind === "approval" || needsYou(w)))
        .map((r) => r.conversation_id),
    ),
    list: list.toSorted((a, b) => b.at - a.at),
    count:
      list.length -
      approvals.list.length +
      approvals.count +
      (questions.data?.length ?? 0) +
      proposed +
      stopped +
      moved,
    error: approvals.query.error,
    ready: approvals.query.data !== undefined,
    retry: () => void approvals.query.refetch(),
  };
}
