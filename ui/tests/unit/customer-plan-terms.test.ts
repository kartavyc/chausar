import type { Object as Obj } from "@/contracts";
import { editablePlan, planDraft, planEdit, planTerms } from "@/features/customers/plan-terms";
import { expect, it } from "vitest";

const line = {
  description: "Paper",
  unit_minor: 10529,
  qty: 2,
  discount_bps: 125,
  tax_bps: 300,
  service: "paper",
  code: "P1",
};
const plan: Obj = {
  id: "ink-plan",
  type: "recurring_plan",
  title: "Ink plan",
  version: 12,
  workspace_id: "fable",
  created_at: 0,
  updated_at: 0,
  archived: false,
  state: "paused",
  fields: {
    customer: "catalogue",
    currency: "USD",
    tax_treatment: "single",
    service: "press",
    due_days: 18,
    every: "month",
    day: 31,
    starts_on: "2099-01-31",
    ends_on: "2099-11-30",
    next_on: "2099-05-31",
    lines: [line, { description: "Ink", qty: 1, unit_minor: 15 }],
  },
};

it("changes terms using the opened version and preserves unedited billing data", () => {
  const terms = planTerms(plan, "catalogue")!;
  const draft = planDraft(terms);
  expect(draft.prices).toEqual(["105.29", "0.15"]);
  expect(planEdit(terms, { ...draft, prices: ["105.29", "00.15"] })).toMatchObject({ changed: false });
  const edited = planEdit(terms, {
    ...draft,
    title: "Quarterly ink",
    every: "quarter",
    ends: "",
    prices: ["105.30", "0.15"],
  });
  expect(edited).toMatchObject({
    changed: true,
    input: {
      id: "ink-plan",
      version: 12,
      title: "Quarterly ink",
      every: "quarter",
      ends_on: null,
      customer: "catalogue",
      currency: "USD",
      tax_treatment: "single",
      service: "press",
      due_days: 18,
      day: 31,
      starts_on: "2099-01-31",
      lines: [
        { ...line, unit_minor: 10530 },
        { description: "Ink", qty: 1, unit_minor: 15 },
      ],
    },
  });
  expect(edited.input).not.toHaveProperty("next_on");
});

it("validates calendar dates and billing days before sending an edit", () => {
  const terms = planTerms(plan, "catalogue")!;
  const draft = planDraft(terms);
  for (const day of ["", "0", "32", "1.5", "3e1"])
    expect(planEdit(terms, { ...draft, day }).problem).toBe("day");
  for (const dates of [{ starts: "" }, { starts: "2099-02-29" }, { ends: "2099-01-01" }])
    expect(planEdit(terms, { ...draft, ...dates }).problem).toBe("dates");
  expect(planEdit(terms, { ...draft, starts: "2096-02-29", ends: "2096-02-29" }).input?.ends_on).toBe(
    "2096-02-29",
  );
});

it("uses exact minor units and refuses ambiguous, over-precision and unsafe amounts", () => {
  for (const [currency, shown, valid, invalid] of [
    ["USD", "105.29", "2.54", "2.541"],
    ["KWD", "10.529", "2.540", "2.5401"],
    ["JPY", "10529", "254", "254.1"],
  ]) {
    const terms = planTerms({ ...plan, fields: { ...plan.fields, currency, lines: [line] } }, "catalogue")!;
    const draft = planDraft(terms);
    expect(draft.prices).toEqual([shown]);
    expect(planEdit(terms, { ...draft, prices: [valid!] }).input?.lines[0]?.unit_minor).toBe(
      currency === "KWD" ? 2540 : 254,
    );
    for (const price of [invalid!, "-2", "₹50", "2e5", "4,2", "9007199254740992", ""])
      expect(planEdit(terms, { ...draft, prices: [price] }).problem).toBe("prices");
  }
  const terms = planTerms(
    { ...plan, fields: { ...plan.fields, currency: "JPY", lines: [line] } },
    "catalogue",
  )!;
  expect(planEdit(terms, { ...planDraft(terms), prices: ["4503599627370496"] }).problem).toBe("total");
});

it("does not edit a record for a different customer, an unavailable plan or a plan of uncertain currency", () => {
  expect(editablePlan(plan, "other")).toBe(false);
  for (const change of [{ state: "ended" }, { archived: true }, { merged_into: "new" }, { type: "contract" }])
    expect(planTerms({ ...plan, ...change }, "catalogue")).toBeNull();
  expect(planTerms({ ...plan, fields: { ...plan.fields, currency: null } }, "catalogue")).toBeNull();
});
