import { readings } from "@/features/dashboards/readings";
import { describe, expect, it } from "vitest";
import { drill, groupLabel, shape, span } from "@/features/dashboards/shape";

const inr = (minor: number) => [{ minor, currency: "INR" }];

describe("dashboard widgets", () => {
  it("draws grouped money as a chart in minor units with its currency", () => {
    const s = shape("bar", {
      total: 2,
      groups: [
        { key: { category: "tools" }, count: 1, measures: { spent: inr(5000) } },
        { key: { category: null }, count: 1, measures: { spent: inr(200) } },
      ],
    });
    expect(s.as).toBe("chart");
    if (s.as !== "chart") return;
    expect(s.labels).toEqual(["tools", "Not set"]);
    expect(s.series[0]?.values).toEqual([5000, 200]);
    expect(s.currency).toBe("INR");
  });
  it("reads a stat from a single group or a count of rows", () => {
    expect(
      shape("stat", { total: 1, groups: [{ key: {}, count: 3, measures: { owed: inr(500000) } }] }),
    ).toMatchObject({
      as: "stat",
      value: expect.stringContaining("5,000"),
    });
    expect(shape("stat", { total: 42, rows: [] })).toEqual({ as: "stat", value: "42" });
  });
  it("says what went wrong instead of drawing nothing", () => {
    expect(shape("bar", { error: "Customers have no field shoe_size." })).toEqual({
      as: "note",
      text: "Customers have no field shoe_size.",
    });
    expect(shape("bar", "nonsense").as).toBe("note");
  });
  it("opens the records behind a bar with the widget's own filters", () => {
    const q = {
      type: "invoice",
      where: [{ field: "state", op: "eq", value: "paid" }],
      group_by: [{ field: "supply_date", bucket: "month" }, { field: "customer" }],
    };
    expect(drill(q, { supply_date: "2026-12", customer: "obj_1" })?.where).toEqual([
      { field: "state", op: "eq", value: "paid" },
      { field: "supply_date", op: "gte", value: "2026-12-01" },
      { field: "supply_date", op: "lt", value: "2027-01-01" },
      { field: "customer", op: "eq", value: "obj_1" },
    ]);
    expect(drill({ op: "money.summary" }, {})).toBeNull();
    expect(span("2026-Q1", "quarter")).toEqual(["2026-01-01", "2026-04-01"]);
    expect(span("2026-Q4", "quarter")).toEqual(["2026-10-01", "2027-01-01"]);
    expect(span("2026-12-28", "week")).toEqual(["2026-12-28", "2027-01-04"]);
    expect(
      drill({ ...q, group_by: [{ field: "supply_date", bucket: "week" }] }, { supply_date: "invalid" }),
    ).toBeNull();
    expect(groupLabel({})).toBe("All");
  });
});

it("adds all groups for headline totals and keeps costs out of the tokens chart", () => {
  const q = {
    total: 9,
    groups: [
      {
        key: { model: "A" },
        count: 3,
        measures: { cost: { currency: "USD", minor: 56 }, tokens: 4321, turns: 3 },
      },
      {
        key: { model: "B" },
        count: 6,
        measures: { cost: { currency: "USD", minor: 98 }, tokens: 8754, turns: 6 },
      },
    ],
  };
  for (const op of ["dashboards.ai_usage", "dashboards.agent_work", "dashboards.workflow_health"]) {
    expect(shape("stat", q, {}, op)).toEqual({ as: "stat", value: "9" });
  }
  expect(shape("bar", q, {}, "dashboards.ai_usage")).toMatchObject({
    series: [{ name: "Tokens", values: [4321, 8754] }],
    currency: undefined,
  });
});

it("keeps mixed amounts separate and never relabels counts as money", () => {
  const dollars = { minor: 1500, currency: "USD" };
  const rows = [
    { key: { city: "Delhi" }, count: 1, measures: { paid: inr(3500) } },
    { key: { city: "Agra" }, count: 2, measures: { paid: [dollars] } },
  ];
  for (const kind of ["stat", "bar"]) {
    const result = shape(kind, { total: 3, groups: rows });
    expect(result).toMatchObject({
      as: "values",
      mixed: true,
      rows: [{ value: expect.stringContaining("INR") }, { value: expect.stringContaining("USD") }],
    });
  }
  const mixed = shape("bar", {
    total: 2,
    groups: [{ key: { city: "East" }, count: 2, measures: { paid: [...inr(3500), dollars], orders: 2 } }],
  });
  expect(mixed).toMatchObject({
    as: "values",
    rows: [{ value: expect.stringMatching(/INR.*USD/) }, { value: "2" }],
  });
});

it("a missing amount and no conversion history cannot stand for zero", () => {
  const groups = [
    { key: { source: "website" }, count: 1, measures: { paid: [] } },
    { key: { source: "events" }, count: 2, measures: { paid: inr(0) } },
  ];
  expect(shape("line", { total: 3, groups })).toMatchObject({ as: "chart", series: [{ values: [null, 0] }] });
  expect(shape("stat", { groups: [], total: 0 }, {}, "dashboards.conversion")).toMatchObject({ as: "note" });
  expect(shape("stat", { total: 0 })).toMatchObject({ as: "stat", value: "0" });
});

it("separates currencies and matching group names across records and snapshots", () => {
  const money = [...inr(0), { minor: 250, currency: "USD" }];
  const source = { key: { source: "web", city: "Delhi" }, measures: { paid: money } };
  const raw = readings({ total: 3, groups: [source] });
  expect(raw.map((r) => [r.currency, r.value])).toEqual([
    [undefined, 3],
    ["INR", 0],
    ["USD", 250],
  ]);
  expect(raw[1]?.key).not.toEqual(raw[2]?.key);
  expect(readings({ groups: [source, source] })).toEqual([]);
  const reorder = readings({ groups: [{ ...source, key: { city: "Delhi", source: "web" } }] });
  expect(reorder[0]?.key).toBe(raw[1]?.key);
  expect(readings({ groups: [{ ...source, measures: { paid: [] } }] })).toEqual([]);
});

it("shows all currencies of a money summary, never the underlying record IDs", () => {
  const summary = {
    paid: undefined,
    earned: {
      INR: { currency: "INR", minor: 300, ids: ["private"] },
      USD: { currency: "USD", minor: 250, ids: ["private"] },
    },
  };
  const result = shape("stat", summary, {}, "money.summary");
  expect(result).toMatchObject({
    as: "values",
    mixed: true,
    rows: [{ value: expect.stringContaining("INR") }, { value: expect.stringContaining("USD") }],
  });
  expect(JSON.stringify(result)).not.toContain("private");
  expect(readings(summary).map((v) => v.value)).toEqual([300, 250]);
});
