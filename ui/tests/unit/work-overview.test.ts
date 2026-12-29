import { describe, expect, it } from "vitest";
import type { Task, TaskState } from "@/contracts";
import { acrossPages, dates, measure, rows } from "@/features/work/overview-data";

const morning = Date.parse("2026-03-10T00:00Z");
const period = dates(morning, "America/New_York");
const scope = { workspace: "w" };
const entry = (id: string, state: TaskState, ended_at?: number, ms = 60000) => ({
  id,
  title: id,
  state,
  created_at: (ended_at ?? morning) - ms,
  ended_at,
  proofs: 1,
});
const batch = (start: number, until = 50) =>
  Array.from({ length: until }, (_, i) => ({
    ...entry(String(start + i), "todo"),
    workspace_id: "w",
    evidence: [],
  })) as unknown as Task[];

describe("workspace task overview", () => {
  it("uses 7 local calendar days across the spring clock change and compares the preceding 7", () => {
    const times = [
      "2026-03-11T04:00Z", // tomorrow
      "2026-03-11T03:59Z",
      "2026-03-04T05:00Z",
      "2026-03-04T04:59Z",
      "2026-02-25T05:00Z",
      "2026-02-25T04:59Z",
    ];
    const list = times.map((time, i) => entry(String(i), "done", Date.parse(time), i * 60000));
    const { groups, median, daily } = measure(list, period);
    expect(groups.recent.map((t) => t.id)).toEqual(["1", "2"]);
    expect(groups.prior.map((t) => t.id)).toEqual(["3", "4"]);
    expect(daily).toEqual([1, 0, 0, 0, 0, 0, 1]);
    expect(median).toBe(90000);
  });
  it("keeps cancellations and open work out of done, including failed attempts with an end time", () => {
    const states: TaskState[] = ["todo", "working", "failed", "stuck", "waiting", "cancelled", "done"];
    const stats = measure(
      states.map((state) => entry(state, state, morning)),
      period,
    );
    expect(stats.groups.blocked.map((t) => t.id)).toEqual(["failed", "stuck"]);
    expect(stats.groups.waiting.map((t) => t.id)).toEqual(["waiting"]);
    expect(stats.groups.todo.map((t) => t.id)).toEqual(["todo"]);
    expect(stats.groups.working.map((t) => t.id)).toEqual(["working"]);
    expect(stats.groups.recent).toHaveLength(1);
    expect(stats.median).toBe(60000);
  });
  it("distinguishes a missing or invalid time from a real duration of zero", () => {
    expect(measure([], period).median).toBeNull();
    expect(measure([entry("bad", "done", morning, -3)], period).median).toBeNull();
    expect(measure([entry("now", "done", morning, 0)], period).median).toBe(0);
    expect(measure([entry("old", "done")], period).undated).toBe(true);
  });
  it("never crosses workspaces or agents, and only retains evidence counts", () => {
    const tasks = batch(0, 1);
    tasks[0]!.evidence = [{ kind: "note", text: "private content" }];
    const page = { tasks, more: false };
    expect(rows(page, { workspace: "other" })).toBeUndefined();
    expect(rows(page, { ...scope, agent: "sara" })).toBeUndefined();
    expect(rows(page, scope)?.[0]?.proofs).toBe(1);
    expect(JSON.stringify(rows(page, scope))).not.toContain("private content");
  });
  it("stops at the end of the earlier period instead of requesting unrelated history", async () => {
    const pages: number[] = [];
    const result = await acrossPages(scope, period, async (offset) => {
      pages.push(offset);
      const tasks = batch(offset);
      if (offset > 0) Object.assign(tasks[49]!, entry("old", "done", Date.parse("2026-02-10T12:00Z")));
      return { tasks, more: true };
    });
    expect(pages).toEqual([0, 50]);
    expect(result).toHaveLength(100);
  });
  it("does not show totals for duplicate, reordered, shortened or truncated scans", async () => {
    const next = (tasks: Task[]) => async () => ({ tasks, more: true });
    expect(await acrossPages(scope, period, next(batch(0)))).toBe("changed");
    expect(await acrossPages(scope, period, next(batch(0, 10)))).toBe("changed");
    const tasks = batch(0);
    Object.assign(tasks[0]!, entry("first", "done", morning));
    expect(await acrossPages(scope, period, next(tasks))).toBe("changed");
    expect(await acrossPages(scope, period, async (offset) => ({ tasks: batch(offset), more: true }))).toBe(
      "limit",
    );
  });
});
