import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import type { Agent, Task } from "@/contracts";
import { TaskQueue } from "@/features/work/queue";
import { prefs } from "@/kit/prefs";

const access = vi.hoisted(() => new Set<string>());
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "studio" }),
  useHas: () => true,
}));
vi.mock("@/shell/role", () => ({ useMay: (op: string) => access.has(op) }));
vi.mock("@/shell/panel", () => ({ canOpen: () => true, openPanel: vi.fn() }));
vi.mock("@/features/agents/use-agents", () => ({ Face: () => null }));
vi.mock("@/features/work/people", () => ({ useResponsiblePeople: () => ({ name: () => "Diya" }) }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Time: ({ at }: { at: number }) => <time dateTime={new Date(at).toISOString()} />,
}));

const now = Date.UTC(2026, 11, 29, 9);
const make = (title: string, state: Task["state"], more: Partial<Task> = {}) =>
  ({ id: title, title, state, workspace_id: "studio", updated_at: now, ...more }) as Task;
const byId = new Map([["a", { id: "a", workspace_id: "studio", name: "Ravi" } as Agent]]);
const render = (list: Task[]) =>
  renderToStaticMarkup(
    <TaskQueue list={list} byId={byId} filtered={false} setAside={false} archived={false} />,
  );
beforeEach(() => {
  const original = prefs.get();
  prefs.set({ ...original, language: "en" });
  access.clear();
  access.add("tasks.get");
  access.add("runs.get");
  return () => prefs.set(original);
});

it("shows each task once, with review and overdue work ahead of the rest and a safe next step", () => {
  const html = render([
    make("Old invoice", "done", { ended_at: now - 1000 }),
    make("Choose paper", "todo"),
    make("Print order", "waiting", { waiting_for: ["paper"] }),
    make("Call customer", "todo", { due_at: now, overdue: true }),
    make("Check deposit", "failed", {
      overdue: true,
      due_at: now,
      review_required: true,
      run_id: "run",
      agent_id: "a",
      responsibility: { person_key: "diya" } as Task["responsibility"],
      problem: "No confirmation",
    }),
    make("Unrelated order", "working", { workspace_id: "elsewhere" }),
  ]);
  expect(html.match(/Check deposit/g)).toHaveLength(1);
  expect(html).toMatch(/Check deposit.*Call customer.*Choose paper.*Print order.*Old invoice/s);
  for (const text of [
    "Review the last attempt",
    "No confirmation",
    "Responsible · Diya",
    "Ravi (agent)",
    "Was due",
    "See what’s missing",
    "Review result",
    new Date(now - 1000).toISOString(),
  ])
    expect(html).toContain(text);
  expect(html).not.toMatch(/Unrelated order|Try again|border-dashed/);
});

it("does not advertise a run review or render a task button after access is removed", () => {
  const tasks = [make("No reply", "stuck", { review_required: true, run_id: "run" })];
  access.delete("runs.get");
  expect(render(tasks)).not.toContain("Review the last attempt");
  access.delete("tasks.get");
  const html = render(tasks);
  expect(html).toContain("No reply");
  expect(html).not.toMatch(/<button|Check the problem/);
});

it("keeps the name, time and next step in Hindi for an unassigned task", () => {
  prefs.set({ ...prefs.get(), language: "hi", theme: "dark" });
  const html = render([make("रसीद जाँचें", "failed")]);
  expect(html).toContain("रसीद जाँचें");
  expect(html).toContain("दिक्कत देखें");
  expect(html).toContain(new Date(now).toISOString());
  expect(html).not.toMatch(/Updated|Unassigned|Check the problem/);
});
