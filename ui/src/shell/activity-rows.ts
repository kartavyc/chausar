import type { Approval, Conversation, Run, Task } from "@/contracts";

type ActivityRow = { key: string; at: number } & (
  | { kind: "chat"; chat: Conversation; run?: Run }
  | { kind: "run"; run: Run }
  | { kind: "task"; task: Task; run?: Run }
  | { kind: "approval"; approval: Approval }
);

/** Merge only records returned by the current workspace's authorized reads. */
export function activityRows(
  workspace: string,
  chats: readonly Conversation[],
  runs: readonly Run[],
  tasks: readonly Task[],
  approvals: readonly Approval[],
): ActivityRow[] {
  const visibleRuns = new Map<string, Run>();
  for (const run of runs) {
    if (run.workspace_id !== workspace || run.kind === "ask") continue;
    const previous = visibleRuns.get(run.id);
    if (!previous || previous.updated_at <= run.updated_at) visibleRuns.set(run.id, run);
  }
  const visibleTasks = tasks.filter(
    (task) =>
      task.workspace_id === workspace &&
      task.agent_id &&
      task.state !== "cancelled" &&
      !task.archived_at &&
      !task.set_aside_at,
  );
  const taskRuns = new Set(visibleTasks.map((task) => task.run_id));
  const latestByChat = new Map<string, Run>();
  const byActivity = (a: { at: number; key: string }, b: { at: number; key: string }) =>
    b.at - a.at || b.key.localeCompare(a.key);
  const runRows: Extract<ActivityRow, { kind: "run" }>[] = [...visibleRuns.values()]
    .filter((run) => !taskRuns.has(run.id) && !(run.kind === "task" && run.task_id))
    .map((run) => ({ kind: "run", key: `run:${run.id}`, at: run.updated_at, run }));
  for (const row of runRows.toSorted(byActivity)) {
    if (!latestByChat.has(row.run.conversation_id)) latestByChat.set(row.run.conversation_id, row.run);
  }

  const chatRows: ActivityRow[] = chats
    .filter((chat) => chat.workspace_id === workspace && chat.state !== "archived")
    .map((chat) => {
      const run = latestByChat.get(chat.id);
      latestByChat.delete(chat.id);
      return {
        kind: "chat",
        key: `chat:${chat.id}`,
        at: Math.max(chat.last_at, run?.updated_at ?? 0),
        chat,
        run,
      };
    });
  const taskRows: ActivityRow[] = visibleTasks.map((task) => {
    const run = task.run_id ? visibleRuns.get(task.run_id) : undefined;
    return {
      kind: "task",
      key: `task:${task.id}`,
      at: Math.max(task.updated_at, run?.updated_at ?? 0),
      task,
      run,
    };
  });
  const approvalRows: ActivityRow[] = approvals
    .filter((approval) => approval.workspace_id === workspace && approval.state === "pending")
    .map((approval) => ({
      kind: "approval",
      key: `approval:${approval.id}`,
      at: approval.updated_at,
      approval,
    }));
  return [
    ...chatRows,
    ...taskRows,
    ...approvalRows,
    ...runRows.filter((row) => latestByChat.get(row.run.conversation_id) === row.run),
  ].toSorted(byActivity);
}
