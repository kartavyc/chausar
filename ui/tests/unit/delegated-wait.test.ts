import { expect, it } from "vitest";
import type { Agent, HelperJob, Wait } from "@/contracts";
import { waitingFor } from "@/features/chat/helpers";

const agents = new Map([
  ["agt_nila", { id: "agt_nila", name: "Nila" } as Agent],
  ["agt_ravi", { id: "agt_ravi", name: "Ravi" } as Agent],
]);
const wait = (task: string, title: string) =>
  ({ id: "wait_" + task, kind: "task", key: "task:" + task, title, until: null, created_at: 1 }) as Wait;
const job = (id: string, task_id: string, agent_id: string, state: HelperJob["state"]) =>
  ({ id, task_id, agent_id, state, parent_run_id: "run_lead", title: task_id }) as HelperJob;
const summary = (jobs: HelperJob[], waits = [wait("hall", "Book the hall")]) =>
  waitingFor("run_lead", waits, jobs, agents);

it("keeps naming who owes a task while the wait on it is open", () => {
  for (const state of [
    "queued",
    "working",
    "checking",
    "waiting",
    "blocked",
    "over_budget",
    "failed",
  ] as const)
    expect(summary([job("run_one", "hall", "agt_nila", state)]), state).toBe(
      "Waiting for Nila (Book the hall)",
    );
});

it("names the latest attempt, and nobody for work that is finished or stopped", () => {
  const first = job("run_one", "hall", "agt_nila", "failed");
  expect(summary([first, job("run_two", "hall", "agt_ravi", "waiting")])).toBe(
    "Waiting for Ravi (Book the hall)",
  );
  for (const state of ["done", "stopped"] as const)
    expect(summary([job("run_one", "hall", "agt_nila", state)]), state).toBe("Book the hall");
});

it("does not borrow a name from another lead's helper", () => {
  const other = { ...job("run_one", "hall", "agt_nila", "working"), parent_run_id: "run_other" };
  expect(summary([other])).toBe("Book the hall");
});
