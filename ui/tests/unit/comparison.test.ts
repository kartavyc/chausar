import { expect, test } from "vitest";
import { compareRows, comparisonQuote, type DataRow } from "@/kit/view/comparison";
import { show } from "@/kit/view/cells";

const row = (id: number, ...cells: unknown[]): DataRow => ({
  id: String(id),
  cells,
  text: cells.map((x) => (typeof x === "number" ? String(x) : show(x))),
});
const price = (minor: number, currency = "INR") => ({ minor, currency });
const lower = { prefer: "lower", points: 2 } as const;
const higher = { prefer: "higher", points: 1 } as const;

test("only explicitly weighted, complete and distinct measurements affect totals", () => {
  const headers = ["Plan", "Price", "Days", "Reviews", "Shipping", "Shared"];
  const rows = [
    row(4, "Oak", price(301), -1, 0, price(800), 2),
    row(2, "Lily", price(300), 2, 3, price(500, "USD"), 2),
    row(6, "Iris", price(300), -1, null, price(100), 2),
  ];
  const initial = compareRows(headers, rows, {});
  expect(initial.result).toBe("");
  expect(initial.total).toBe(0);
  expect(initial.fields.map((f) => f.numeric)).toEqual([false, true, true, false, false, false]);
  const active = compareRows(headers, rows, { 1: lower, 2: higher, 3: higher, 4: lower, 5: higher });
  expect(active.result).toBe("Most points · Lily");
  expect(active.scores).toEqual([0, 3, 2]);
  expect(active.fields[3]!.values).toEqual(["0", "3", "Unknown"]);
  expect(active.fields[4]!.reason).toBe("Different currencies");
  expect(active.total).toBe(3);
  expect(comparisonQuote("Plans", active, true)).toContain("Row 3 | Lily | ₹3 | 2 | 3 | $5 (USD) | 3/3");
  expect(comparisonQuote("Plans", active, true)).not.toContain("Shared");
  expect(rows[1]!.cells[1]).toEqual(price(300));
});
test("zero, losses and fractional measurements stay distinct and tied choices earn equal points", () => {
  const headers = ["Option", "Net"];
  const active = compareRows(headers, [row(0, "A", 0), row(1, "B", 0), row(2, "C", -0.0001)], { 1: higher });
  expect(active.result).toBe("Tied for the lead · A, B");
  expect(active.scores).toEqual([1, 1, 0]);
  expect(active.fields[1]!.values).toEqual(["0", "0", "-0.0001"]);
});
test("ambiguous names and identical labels preserve original row and column identity", () => {
  const result = compareRows(["Plan", "Size", "Size"], [row(4, "Maple", 22, 7), row(0, "Maple", 18, 8)], {
    1: higher,
    2: higher,
  });
  expect(result.names.map((n) => n.label)).toEqual(["Row 5", "Row 1"]);
  expect(result.fields.map((f) => f.label)).toEqual(["Plan", "Size (2)", "Size (3)"]);
  expect(result.result).toBe("All options tied");
});
test("invalid weights, incomplete metrics and numeric-looking strings never get points", () => {
  for (const raw of [
    null,
    undefined,
    "",
    " ",
    "2",
    "2 km",
    "$2",
    false,
    price(1),
    Infinity,
    NaN,
    Number.MAX_SAFE_INTEGER + 1,
  ]) {
    const value = compareRows(["Fee"], [row(0, 1), row(1, raw)], { 0: lower });
    expect(value.scores).toEqual([0, 0]);
    expect(value.result).toBe("");
  }
  for (const points of [-1, 0, 2.5, 6, Infinity]) {
    expect(compareRows(["Fee"], [row(0, 1), row(1, 2)], { 0: { ...lower, points } }).total).toBe(0);
  }
});
