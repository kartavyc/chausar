import { expect, test } from "vitest";
import { deadlineValue, localDeadline } from "@/features/routines/deadline";
import { handoffLine, routineOrigin } from "@/features/routines/origin";
import { outcomes } from "@/features/routines/words";

test("editing preserves an unchanged instant and rejects invalid local times", () => {
  const at = Date.parse("2027-01-04T11:16:52.350+05:30");
  const text = localDeadline(at);
  expect(deadlineValue(text, at)).toBe(at);
  expect(deadlineValue(text)).toBe(at - 52350);
  expect(deadlineValue("2027-02-29T12:00")).toBeUndefined();
  expect(deadlineValue("")).toBeUndefined();
});

test("a deadline, verified success and a trial have distinct history labels", () => {
  const names = { agent: () => undefined, workflow: () => undefined };
  const log = {
    id: 1,
    routine_id: "r",
    run_id: null,
    at: 10000,
    due_at: 1000,
    note: null,
    source: "schedule",
  };
  expect(routineOrigin({ ...log, outcome: "cutoff" }, names)).toContain("Deadline reached");
  expect(
    routineOrigin(
      { ...log, outcome: "completed", provenance: { by: "system:routines", caller_run_id: "one" } },
      names,
    ),
  ).toBe("The agent reported success.");
  expect(routineOrigin({ ...log, source: "test", outcome: "done" }, names)).toBe(
    "Test in a separate conversation",
  );
  expect(outcomes.completed).not.toEqual(outcomes.cutoff);
});

test("history names a failed, skipped or interrupted agent step with its round", () => {
  const step = { title: "Check stock", node_id: "stock", run_id: "child", iter: "batch:3" };
  expect(handoffLine({ ...step, reason: "failed" })).toContain("Check stock (batch:3)” failed");
  expect(handoffLine({ ...step, reason: "earlier_failure" })).toContain("never started");
  expect(handoffLine({ ...step, reason: "path_not_taken" })).toContain("path this run skipped");
  expect(handoffLine({ ...step, reason: "stopped" })).toContain("stopped before");
  expect(handoffLine({ ...step, reason: "interrupted" })).toContain("stopped during");
});
