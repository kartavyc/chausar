import { expect, it } from "vitest";
import type { Approval, Conversation, Run, Task } from "@/contracts";
import { activityRows } from "@/shell/activity-rows";

const workspace_id = "ws_fixture";
const chat = (id: string, last_at: number, detail: Partial<Conversation> = {}) =>
  ({ id, workspace_id, last_at, state: "open", ...detail }) as Conversation;
const run = (id: string, conversation_id: string, updated_at: number, detail: Partial<Run> = {}) =>
  ({ id, workspace_id, conversation_id, updated_at, kind: "chat", ...detail }) as Run;
const task = (id: string, updated_at: number, detail: Partial<Task> = {}) =>
  ({ id, workspace_id, updated_at, agent_id: "agt_fixture", state: "waiting", ...detail }) as Task;
const approval = (id: string, updated_at: number, detail: Partial<Approval> = {}) =>
  ({ id, workspace_id, updated_at, state: "pending", ...detail }) as Approval;

it("orders mixed activity by changes, ignoring pin order and duplicate attempts", () => {
  const rows = activityRows(
    workspace_id,
    [chat("pinned", 1, { pinned: true, updated_at: 90 }), chat("reply", 30), chat("waiting", 4)],
    [
      run("waiting", "waiting", 32, { state: "waiting", created_at: 4 }),
      run("waiting", "waiting", 7, { state: "queued" }),
      run("first", "first_work_chat", 25, { kind: "task", task_id: "proof" }),
      run("second", "second_work_chat", 8, { kind: "task", task_id: "proof" }),
    ],
    [task("proof", 44, { run_id: "second", state: "done" })],
    [approval("permission", 38)],
  );
  expect(rows.map(({ key, at }) => [key, at])).toEqual([
    ["task:proof", 44],
    ["approval:permission", 38],
    ["chat:waiting", 32],
    ["chat:reply", 30],
    ["chat:pinned", 1],
  ]);
  expect(rows[2]).toMatchObject({ run: { state: "waiting" } });
});

it("leaves out other workspaces, private question runs, and withdrawn work", () => {
  const outside = { workspace_id: "ws_other" };
  const rows = activityRows(
    workspace_id,
    [chat("other", 10, outside)],
    [run("other", "from_other", 11, outside), run("private", "side_chat", 12, { kind: "ask" })],
    [task("other", 13, outside), task("archived", 14, { archived_at: 20 })],
    [approval("other", 15, outside), approval("withdrawn", 16, { state: "withdrawn" })],
  );
  expect(rows).toEqual([]);
});
