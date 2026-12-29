import type { Task, TaskPage } from "@/contracts";
import { dayReader, shift } from "@/features/routines/week-days";

export function dates(today: number, zone: string) {
  const day = dayReader(zone);
  return { day, today, zone, start: shift(today, -6), prior: shift(today, -13) };
}

export type Dates = ReturnType<typeof dates>;
type Scope = { workspace: string; agent?: string };
type Item = Pick<Task, "id" | "title" | "state" | "created_at" | "ended_at"> & { proofs: number };
export type Bucket = "recent" | "prior" | "todo" | "working" | "waiting" | "blocked";

export function elapsed(task: Item) {
  return task.ended_at != null && task.created_at <= task.ended_at ? task.ended_at - task.created_at : null;
}
export function measure(tasks: Item[], dates: Dates) {
  const groups: Record<Bucket, Item[]> = {
    recent: [],
    prior: [],
    todo: [],
    working: [],
    waiting: [],
    blocked: [],
  };
  const daily = Array<number>(7).fill(0);
  let undated = false;
  for (const task of tasks) {
    switch (task.state) {
      case "todo":
      case "working":
      case "waiting":
        groups[task.state].push(task);
        break;
      case "failed":
      case "stuck":
        groups.blocked.push(task);
        break;
      case "done": {
        if (task.ended_at == null) {
          undated = true;
          break;
        }
        const end = dates.day(task.ended_at);
        if (end < dates.prior || end > dates.today) break;
        groups[end < dates.start ? "prior" : "recent"].push(task);
        if (end >= dates.start) daily[(end - dates.start) / 86400000]!++;
      }
    }
  }
  const times = groups.recent
    .map(elapsed)
    .filter((n): n is number => n !== null)
    .sort((a, b) => a - b);
  const middle = Math.floor(times.length / 2);
  const median =
    !times.length || times.length !== groups.recent.length
      ? null
      : times.length % 2
        ? times[middle]!
        : (times[middle - 1]! + times[middle]!) / 2;
  return { groups, median, daily, undated };
}

// Retain only the fields used in the review. Never keep task results or evidence contents in a second cache.
export function rows(page: TaskPage, scope: Scope) {
  const tasks: Item[] = [];
  for (const task of page.tasks) {
    if (task.workspace_id !== scope.workspace || (scope.agent && task.agent_id !== scope.agent)) return;
    const { id, title, state, created_at, ended_at } = task;
    tasks.push({ id, title, state, created_at, ended_at, proofs: task.evidence.length });
  }
  return tasks;
}

// tasks.board (agents/task/board.rs) orders every open task before closed tasks,
// then by ended_at descending. A dated finish older than both periods is a safe
// boundary. Never publish a partial page count as a workspace total.
export async function acrossPages(scope: Scope, dates: Dates, read: (offset: number) => Promise<TaskPage>) {
  const seen = new Set<string>();
  const all: Item[] = [];
  let last: number | undefined;
  for (let page = 0; page < 20; page++) {
    const part = await read(all.length);
    const batch = rows(part, scope);
    if (!batch || (part.more && batch.length !== 50)) return "changed";
    for (const task of batch) {
      if (seen.has(task.id)) return "changed";
      seen.add(task.id);
      if (task.state === "done" || task.state === "cancelled") {
        const at = task.ended_at ?? -Infinity;
        if (last !== undefined && at > last) return "changed";
        last = at;
      } else if (last !== undefined) return "changed";
      all.push(task);
    }
    if (!part.more || (last !== undefined && Number.isFinite(last) && dates.day(last) < dates.prior))
      return all;
  }
  return "limit";
}
