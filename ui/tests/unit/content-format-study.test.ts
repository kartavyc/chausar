import { describe, expect, it } from "vitest";
import { compare } from "@/features/content/format-study/compare";
import {
  blank,
  columns,
  group,
  identity,
  importPosts,
  problem,
  type Observation,
} from "@/features/content/format-study/observations";

function post(n: number, patch: Partial<Observation> = {}): Observation {
  return {
    ...blank,
    account: "@shop",
    platform: "instagram",
    post: "item" + n,
    series: "Short Hindi demos",
    objective: "views",
    hours: "168",
    date: "2025-01-05",
    count: String(n),
    delivery: "organic",
    hook: n > 30 ? "question" : "scene",
    ...patch,
  };
}
const history = Array.from({ length: 40 }, (_, i) => post(i + 1));
const csv = (...rows: Observation[]) =>
  [columns.join(","), ...rows.map((o) => columns.map((k) => o[k]).join(","))].join("\n");

describe("Format study", () => {
  it("pairs the top ten with distinct typical posts nearest the account median, independent of input order", () => {
    const checked = compare(history);
    expect(checked.pairs).toHaveLength(10);
    expect(checked.middle).toBe(20.5);
    expect(checked.pairs.map((p) => Number(p.stronger.count))).toEqual([
      40, 39, 38, 37, 36, 35, 34, 33, 32, 31,
    ]);
    expect(checked.pairs.map((p) => Number(p.typical.count)).sort((a, b) => a - b)).toEqual([
      16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    ]);
    expect(checked.signal).toMatchObject({
      part: "hook",
      tag: "question",
      stronger: 10,
      typical: 0,
      known: 10,
    });
    expect(compare(history.toReversed())).toEqual(checked);
  });
  it("keeps other accounts, series, ages, objectives and platforms separate even for identical counts", () => {
    const rows = [
      post(1),
      post(2, { account: "SHOP" }),
      post(3, { account: "shop2" }),
      post(4, { platform: "x" }),
      post(5, { hours: "24" }),
      post(6, { objective: "sales" }),
      post(7, { series: "English" }),
    ];
    expect(Map.groupBy(rows, group).size).toBe(6);
    expect(compare(rows).pairs).toHaveLength(0);
    expect(identity(post(1, { account: "SHOP", hours: "24", objective: "sales" }))).toBe(identity(post(1)));
  });
  it("omits unchecked labels pairwise, preserves absence and points to counterexamples", () => {
    const result = compare(
      history.map((o) =>
        o.count === "40" ? { ...o, hook: "unknown" } : o.count === "39" ? { ...o, hook: "absent" } : o,
      ),
    );
    expect(result.signal).toMatchObject({ known: 9, stronger: 8, typical: 0, exception: "item39" });
    expect(result.differences.find((d) => d.tag === "absent")).toMatchObject({ known: 9, stronger: 1 });
    expect(result.differences.some((d) => d.tag === "unknown")).toBe(false);
  });
  it("rejects thin, tied or distant matches, and excludes boosted and unverified distribution", () => {
    expect(compare(history.slice(0, 3)).pairs).toEqual([]);
    expect(compare(history.map((o) => ({ ...o, count: "0" }))).pairs).toEqual([]);
    expect(
      compare(history.map((o) => (Number(o.count) > 30 ? { ...o, date: "2025-05-01" } : o))).pairs,
    ).toEqual([]);
    const result = compare([
      ...history.slice(0, 4),
      post(500, { delivery: "paid" }),
      post(600, { delivery: "exceptional" }),
      post(700, { delivery: "unknown" }),
    ]);
    expect(result).toMatchObject({ eligible: 4, middle: 2.5 });
    expect(result.pairs).toHaveLength(1);
    expect(result.signal).toBeUndefined();
  });
  it("imports quoted CSV or tab-separated values while dropping unrelated text and retaining zero", () => {
    const row = post(0);
    expect(importPosts(csv(row).replace("Short Hindi demos", '"Reels, short"'), [])[0]?.series).toBe(
      "Reels, short",
    );
    expect(importPosts(csv(row).replaceAll(",", "\t"), [])).toEqual([row]);
    const minimal = columns.slice(0, 9);
    const text = [minimal.join(",") + ",text", minimal.map((k) => row[k]).join(",") + ",do not store"].join(
      "\n",
    );
    expect(importPosts(text, [])).toEqual([{ ...row, hook: "unknown" }]);
  });
  it("rejects invalid rows atomically and never merges a duplicate, even across cohorts", () => {
    const prev = [post(0)];
    expect(() => importPosts(csv(post(1), post(0, { account: "SHOP", hours: "72" })), prev)).toThrow("Row 3");
    expect(prev).toEqual([post(0)]);
    expect(() => importPosts(csv(post(1), post(1)), [])).toThrow("Row 3");
    expect(() => importPosts(csv(post(1, { count: "" })), [])).toThrow("Row 2");
    for (const patch of [
      { count: "1.2" },
      { count: "-1" },
      { count: "1e6" },
      { hours: "0" },
      { date: "2025-02-30" },
      { date: "2999-01-01" },
      { account: "@" },
      { post: "https://example.test" },
      { hook: "constructor" },
      { delivery: "none" },
      { platform: "__proto__" },
    ]) {
      expect(problem(post(1, patch))).toBeTruthy();
    }
    expect(() => importPosts("a".repeat(1024 * 1024 + 1), [])).toThrow("1 MB");
  });
});
