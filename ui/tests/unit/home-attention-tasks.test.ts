import { describe, expect, it } from "vitest";
import type { Insight, Task } from "@/contracts";
import { boardPage, remainingAssignments, taskNeeds } from "@/features/home/attention-tasks";
import { headline } from "@/features/home/headline";
import { priority, suggestionsFor } from "@/features/home/priority";

const task = (id: string, changes: Partial<Task> = {}) =>
  ({
    id,
    workspace_id: "shop",
    state: "todo",
    updated_at: 1,
    due_at: 100,
    overdue: false,
    ...changes,
  }) as Task;

describe("Today task attention", () => {
  it("uses the engine's overdue selection before the deadline job updates its flag", () => {
    const late = task("late");
    const [need] = taskNeeds("shop", [], [late]);
    expect(need).toMatchObject({ kind: "overdue", key: late.id, task: { overdue: true } });
    expect(late.overdue).toBe(false);
    expect(priority(need!)).toBeLessThan(priority(taskNeeds("shop", [task("help", { state: "stuck" })])[0]!));
    expect(taskNeeds("shop", [task("not blocked")], [task("no date", { due_at: null })])).toEqual([]);
  });

  it("keeps one actionable blocker and one overdue assignment, leaving other assignments alone", () => {
    const blocked = task("blocked", { state: "stuck", problem: "Missing date" });
    const failed = task("failed", { state: "failed" });
    const assigned = task("assigned", { state: "working" });
    const next = task("next");
    const needs = taskNeeds("shop", [blocked, failed], [assigned, blocked, failed]);
    expect(needs.map((n) => [n.kind, n.key])).toEqual([
      ["stuck", "blocked"],
      ["stuck", "failed"],
      ["overdue", "assigned"],
    ]);
    expect(needs[0]?.task.problem).toBe("Missing date");
    const shown = new Set(needs.map((n) => n.key));
    expect(remainingAssignments("shop", shown, [assigned, blocked, failed, next])).toEqual([next]);
    const finding = { kind: "stuck_work", state: "open", evidence: [blocked.id] } as Insight;
    const interrupted = { ...finding, state: "review" };
    expect(suggestionsFor([finding, interrupted], needs, new Set())).toEqual([interrupted]);
  });

  it("keeps newer blocker details when the overdue page is older", () => {
    const before = task("changed");
    const now = task("changed", { state: "stuck", updated_at: 2, problem: "Missing proof" });
    expect(taskNeeds("shop", [now], [before])).toMatchObject([{ kind: "stuck", task: now }]);
  });

  it("ignores disabled or failed reads, other workspaces and work off the active board", () => {
    const tasks = [
      task("private", { workspace_id: "other" }),
      task("done", { state: "done" }),
      task("dropped", { state: "cancelled" }),
      task("quiet", { set_aside_at: 0 }),
      task("archived", { archived_at: 1, state: "failed" }),
    ];
    expect(taskNeeds("shop", tasks, tasks)).toEqual([]);
    expect(remainingAssignments("shop", new Set(), tasks)).toEqual([]);
    const data = { tasks, more: true };
    expect(boardPage({ isEnabled: false, isSuccess: true, data })).toBeUndefined();
    expect(boardPage({ isEnabled: true, isSuccess: false, data })).toBeUndefined();
    expect(boardPage({ isEnabled: true, isSuccess: true, data })).toBe(data);
  });

  it("never presents a page size as a complete total", () => {
    const counts = { needs: 50, yours: 0, next: 0, aside: 0, moreTasks: true };
    expect(headline(counts, false)).toBe("At least 50 things need you");
    expect(headline({ ...counts, next: 1 }, false)).toBe("At least 51 things for today");
  });
});
