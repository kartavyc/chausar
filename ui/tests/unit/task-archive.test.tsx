import { Tooltip } from "radix-ui";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, afterEach, expect, it, vi } from "vitest";
import type { Conversation, Task } from "@/contracts";
import { checklistItem } from "@/features/chat/checklist";
import { ArchiveTask } from "@/features/work/archive";
import TaskPanel from "@/features/work/task-panel";
import { prefs } from "@/kit/prefs";

const hooks = vi.hoisted(() => ({ task: vi.fn(), mutate: vi.fn(), has: true, may: ["*"] }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "ws_test", name: "Paper studio" }),
  useStatus: () => ({ state: "online" }),
  useHas: (op: string) => hooks.has || !["tasks.archive", "tasks.restore"].includes(op),
  useOp: (op: string) =>
    op === "tasks.get"
      ? { data: hooks.task(), isSuccess: true }
      : op === "people.me"
        ? {
            data: hooks.may.includes("*")
              ? { role: "owner", host_owner: true }
              : { role: "member", may: hooks.may },
          }
        : { data: undefined },
  useAction: () => ({ mutate: hooks.mutate, isPending: false }),
}));
// The shared clock has no server value, and the time a task was added is not what this is about.
vi.mock("@/kit/time", async (original) => ({
  ...(await original<typeof import("@/kit/time")>()),
  Time: () => null,
}));

const original = prefs.get();
beforeEach(() => {
  hooks.has = true;
  hooks.may = ["*"];
});
afterEach(() => prefs.set(original));

const task = {
  id: "tsk_venue",
  workspace_id: "ws_test",
  title: "Find a venue",
  state: "todo",
  origin: "checklist:one",
  about: { type: "conversation", id: "cnv_main" },
  attempts: 0,
  criteria: [],
  evidence: [],
  depends_on: [],
  waiting_for: [],
  created_at: 1,
  updated_at: 2,
} as unknown as Task;
const kept = { ...task, archived_at: 3 } as Task;

const control = (value: Task) => renderToStaticMarkup(<ArchiveTask task={value} />);
function panel(value: Task) {
  hooks.task.mockReturnValue(value);
  return renderToStaticMarkup(
    <Tooltip.Provider>
      <TaskPanel id={value.id} />
    </Tooltip.Provider>,
  );
}

it("offers the archive only for work that is not going on", () => {
  for (const state of ["todo", "stuck", "failed", "done", "cancelled"] as const)
    expect(control({ ...task, state })).toContain("Archive");
  for (const state of ["working", "waiting"] as const) expect(control({ ...task, state })).toBe("");
  expect(control(kept)).toContain("Restore");
});

it("offers nothing on an older engine, or to someone who is not the owner", () => {
  hooks.has = false;
  expect(control(task) + control(kept)).toBe("");
  hooks.has = true;
  hooks.may = ["tasks.get", "tasks.update"];
  expect(control(task) + control(kept)).toBe("");
});

it("leaves only Restore on an archived task", () => {
  const open = panel(task);
  expect(open).toContain("Mark as done");
  expect(open).toContain("Drop it");
  expect(open).not.toContain("Task archived");
  const html = panel(kept);
  expect(html).toContain("Task archived");
  expect(html).toContain("Restore it to change or continue it.");
  expect(html).toContain("Restore</");
  for (const gone of ["Mark as done", "Drop it", "Choosing an agent starts the task."])
    expect(html).not.toContain(gone);
  for (const state of ["stuck", "failed", "done", "cancelled"] as const)
    expect(panel({ ...kept, state })).not.toMatch(/Return to to-do|Try again|Do it again/);
});

it("tells a teammate who can bring it back", () => {
  hooks.may = ["tasks.get", "tasks.update"];
  const html = panel(kept);
  expect(html).toContain("The owner can restore it.");
  expect(html).not.toContain("Restore</");
  expect(html).not.toContain("Mark as done");
});

it("shows archived work in Hindi", () => {
  prefs.set({ ...original, language: "hi" });
  const html = panel(kept);
  expect(html).toContain("काम संग्रह में है");
  expect(html).toContain("वापस लाएँ");
  expect(html).not.toMatch(/Task archived|Everything about this task/);
  expect(control(task)).toContain("संग्रह में रखें");
});

it("never leaves a live checkbox on an archived checklist item", () => {
  const room = { id: "cnv_main", workspace_id: "ws_test" } as Conversation;
  expect(checklistItem(task, room)).toBe(true);
  expect(checklistItem(kept, room)).toBe(false);
});
