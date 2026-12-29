import { expect, it } from "vitest";
import type { Flag, Todo } from "@/contracts";
import { OWNER_WORK, openDecisions } from "@/features/careers/words";

const flag: Flag = {
  id: "lost",
  candidate_id: "mira",
  kind: "ops",
  state: "open",
  summary: "Check with the employer.",
  created_at: 1,
  deadline_at: 2,
};
const check: Todo = {
  id: "check",
  candidate_id: "mira",
  kind: "check_application",
  state: "open",
  detail: flag.summary,
  data: { flag_id: flag.id, application_id: "application" },
  created_at: 1,
};

it("counts one arrival check, keeping a second problem even for the same person and employer", () => {
  const second = { ...flag, id: "other" };
  expect(OWNER_WORK.has(check.kind)).toBe(true);
  expect(openDecisions([flag, second], [check])).toEqual([second]);
  expect(openDecisions([flag], [])).toEqual([flag]);
  expect(openDecisions([{ ...flag, state: "cleared" }], [])).toEqual([]);
});

it("never hides an unrelated alert behind another person's task or an obsolete check", () => {
  for (const task of [
    { ...check, candidate_id: "sam" },
    { ...check, state: "done" as const },
    { ...check, kind: "submit" },
    { ...check, data: {} },
  ]) {
    expect(openDecisions([flag], [task])).toEqual([flag]);
  }
  const calendar = { ...flag, kind: "interview" };
  expect(openDecisions([calendar], [check])).toEqual([calendar]);
});
