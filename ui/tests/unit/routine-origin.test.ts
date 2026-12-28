import { expect, it } from "vitest";
import type { RoutineLog } from "@/contracts";
import { prefs } from "@/kit/prefs";
import {
  callerConversation,
  currentRun,
  missedTimes,
  requestedBy,
  routineOrigin,
} from "@/features/routines/origin";
import { causeWords } from "@/features/workflows/words";

const names = {
  agent: (id: string) => (id === "a" ? "Mira" : "Owner"),
  workflow: (id: string) => (id === "w" ? "Weekly stock" : undefined),
};
const past: RoutineLog = {
  id: 1,
  routine_id: "r",
  due_at: Date.parse("2026-12-01T03:30:00Z"),
  at: Date.parse("2026-12-01T03:45:00Z"),
  source: "schedule",
  outcome: "done",
  run_id: "r1",
  note: "Twelve crates",
};

it("keeps the real source beside the result and never guesses who made an old request", () => {
  expect(requestedBy("agent:a", names)).toBe("Requested by Mira, an agent");
  expect(requestedBy("agent:b", names)).toBe("Requested by an agent");
  expect(requestedBy("workflow:w", names)).toContain("Weekly stock");
  expect(requestedBy("owner", names)).toBe("Requested by the owner");
  expect(requestedBy("person:device", names)).toBe("Requested by another person");
  expect(routineOrigin({ ...past, source: "manual" }, names)).toBe("Requester not recorded");
  expect(causeWords({ by: "agent:a", source: "manual" })).toBe("Started by an agent");
});

it("shows the original zone, covered times and the difference between skipping and catching up", () => {
  const details = {
    by: "system:routines",
    schedule: { cron: "0 9 * * *", timezone: "Asia/Kolkata" },
    missed: 3,
  };
  const caught = routineOrigin({ ...past, provenance: { ...details, catch_up: "once" } }, names);
  expect(caught).toContain("Every day at 09:00");
  expect(caught).toContain("Asia/Kolkata");
  expect(caught).toContain("3 missed times");
  expect(caught).toContain("Caught up in one run");
  const skipped = routineOrigin(
    { ...past, outcome: "missed", run_id: null, provenance: { ...details, catch_up: "skip" } },
    names,
  );
  expect(skipped).toContain("Missed times left out");
  expect(skipped).not.toContain("Caught up");
  expect(routineOrigin(past, names)).not.toContain("Kolkata");
});

it("only links a verified caller to a chat in the same workspace", () => {
  const run = {
    id: "work",
    agent_id: "m",
    workspace_id: "print",
    conversation_id: "proof",
    kind: "chat",
  } as const;
  expect(callerConversation("work", "agent:m", "print", run)).toEqual({
    to: "/chat/proof",
    label: "Open the original chat",
  });
  expect(callerConversation("work", "agent:m", "print", { ...run, kind: "task" })?.label).toBe(
    "See the conversation",
  );
  expect(callerConversation("work", "agent:m", "print")).toBeUndefined();
  expect(callerConversation("work", "agent:m", "other", run)).toBeUndefined();
  expect(callerConversation("work", "agent:x", "print", run)).toBeUndefined();
  expect(callerConversation("other", "agent:m", "print", run)).toBeUndefined();
});

it("shows a lower bound when counting reached the limit", () => {
  expect(missedTimes(9999)).toContain("At least");
  expect(missedTimes(1)).toBe("1 missed time");
});

it("links to the open root and warns when it started from an earlier revision", () => {
  expect(currentRun({ run_id: null, revision: "new" })).toBeUndefined();
  const row = { run_id: "old/run", run_revision: "old", revision: "new" };
  expect(currentRun(row)).toEqual({
    to: "/workflows/runs/old%2Frun",
    notice: "This run started with an earlier version of the routine.",
  });
  expect(currentRun({ ...row, revision: "old" })?.notice).toBe("A run is already in progress.");
  expect(currentRun({ ...row, run_revision: null })?.notice).not.toContain("earlier version");
});

it("explains late recovery in the recorded zone without claiming that a failed run caught up", () => {
  const provenance = {
    by: "system:routines",
    schedule: { every: "1h", timezone: "Asia/Kolkata" },
    missed: 3,
    late_by_minutes: 15,
  };
  const late = { ...past, provenance };
  const text = routineOrigin({ ...late, outcome: "failed" }, names);
  expect(text).toContain("One catch-up run started");
  expect(text).not.toContain("Caught up in one run");
  expect(text).toContain("Started 15 minutes late");
  expect(text.match(/Asia\/Kolkata/g)).toHaveLength(2);
  expect(routineOrigin({ ...late, source: "manual" }, names)).not.toContain("late");
  expect(routineOrigin({ ...late, run_id: null, outcome: "skipped" }, names)).not.toContain("late");
  const before = prefs.get();
  try {
    prefs.set((p) => ({ ...p, language: "hi" }));
    expect(routineOrigin(late, names)).toContain("15 मिनट देर से");
    expect(currentRun({ run_id: "one", revision: "current" })?.notice).toContain("पहले से");
  } finally {
    prefs.set(before);
  }
});
