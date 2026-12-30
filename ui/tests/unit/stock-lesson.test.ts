import { expect, it } from "vitest";
import type { Skill } from "@/contracts";
import {
  columns,
  example,
  practice,
  rehearse,
  reports,
  result,
  savedCheck,
  stockLesson,
  type Check,
} from "@/features/browser/stock-lesson";

const corrected: Check = { column: "free", report: "balance" };
function proposal(check = corrected): Skill {
  const { body, goal } = stockLesson(check);
  return {
    id: "stock",
    name: "count-sheets",
    workspace_id: "press",
    origin: "browser-lesson",
    description: goal,
    created_at: 1,
    updated_at: 1,
    state: "draft",
    uses: 0,
    helped: 0,
    proposed: {
      id: "v1",
      version: 1,
      state: "proposed",
      by: "owner",
      description: goal,
      body,
      files: [],
      meta: {},
      runs: [],
      why: "",
      created_at: 1,
    },
  };
}

it("works from each reviewed choice and finds the matching size even when the row moves", () => {
  for (const column of columns)
    for (const report of reports) {
      const check = { column, report };
      const draft = proposal(check);
      expect(savedCheck(draft, "press")).toEqual(check);
      const summary =
        report === "shortage" ? "No shortage" : column === "total" ? "60 sheets left" : "35 sheets left";
      expect(rehearse(draft, structuredClone(draft), "press", practice)).toContain(summary);
    }
  expect(result(example, corrected)).toContain("Short by 20 sheets");
  expect(result({ ...practice, quantity: 115 }, corrected)).toContain("0 sheets left");
  for (const stock of [[], [...practice.stock, ...practice.stock]]) {
    expect(result({ ...practice, stock }, corrected)).toBe("Check the paper size with the owner.");
  }
});

it("refuses a wrong business or a replaced, edited, withdrawn or accepted proposal", () => {
  const draft = proposal();
  const version = draft.proposed!;
  expect(savedCheck(draft, "bindery")).toBeUndefined();
  for (const changed of [
    { workspace_id: "bindery" },
    { id: "copy" },
    { name: "copy" },
    { updated_at: 2 },
    { origin: "manual" },
    { proposed: null },
    { state: "active" as const, current: version },
    { proposed: { ...version, id: "replacement" } },
    { proposed: { ...version, version: 2 } },
    { proposed: { ...version, by: "agent" } },
    { proposed: { ...version, body: version.body + "\nExtra step" } },
    { proposed: { ...version, files: [{ path: "note", text: "Outside text" }] } },
    proposal({ column: "total", report: "balance" }),
  ]) {
    const other = { ...draft, ...changed };
    expect(rehearse(draft, other, "press", practice)).toBeUndefined();
    expect(rehearse(other, draft, "press", practice)).toBeUndefined();
  }
});
