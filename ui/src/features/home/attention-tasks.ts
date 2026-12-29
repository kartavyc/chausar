import type { Task, TaskPage } from "@/contracts";

export type TaskNeed = { kind: "stuck" | "overdue"; key: string; at: number; task: Task };

export const boardTopics = ["agents", "runs", "devices", "workspaces", "privacy"];

// A disabled or refused read can still have the last successful page in cache.
export function boardPage(query: { isEnabled: boolean; isSuccess: boolean; data?: TaskPage }) {
  return query.isEnabled && query.isSuccess ? query.data : undefined;
}

function active(task: Task, workspace: string) {
  return (
    task.workspace_id === workspace &&
    task.archived_at == null &&
    task.set_aside_at == null &&
    task.state !== "done" &&
    task.state !== "cancelled"
  );
}

const blocked = (task: Task) => task.state === "stuck" || task.state === "failed";

export function taskNeeds(workspace: string, help: Task[] = [], overdue: Task[] = []): TaskNeed[] {
  const tasks = new Map<string, Task>();
  for (const task of help) {
    if (active(task, workspace) && blocked(task)) tasks.set(task.id, task);
  }
  // The board compares due_at with the engine clock. The stored flag can
  // trail that check until the deadline job runs, even for a blocked task.
  for (const task of overdue) {
    if (!active(task, workspace) || task.due_at == null) continue;
    const previous = tasks.get(task.id);
    if (previous && previous.updated_at > task.updated_at) continue;
    tasks.set(task.id, task.overdue ? task : { ...task, overdue: true });
  }
  return Array.from(tasks.values(), (task) => ({
    kind: blocked(task) ? "stuck" : "overdue",
    key: task.id,
    at: task.updated_at,
    task,
  }));
}

export function remainingAssignments(workspace: string, shown: Set<string>, tasks: Task[] = []) {
  return tasks.filter((task) => active(task, workspace) && !blocked(task) && !shown.has(task.id));
}
