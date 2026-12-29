import { describe, expect, it } from "vitest";
import {
  ambiguousTags,
  baseline,
  day,
  highest,
  matchingPosts,
  parseCount,
  posted,
  rate,
  businessCode,
  validReading,
  type Reading,
  type Result,
} from "@/features/social/results";

const now = Date.UTC(2025, 11, 31);
function result(age = 0, changes: Partial<Reading["counts"]> = {}): Result {
  return {
    post: {
      id: String(age),
      workspace_id: "shop",
      channel: "instagram",
      account: "Shop",
      connection_id: "a",
      about_id: "client",
      platform: "Instagram",
      ad: false,
      ai_made: false,
      due_at: now - (age + 8) * day,
      created_at: 1,
      updated_at: 2,
      seen: "version",
      lines: [],
      text: "A fitting",
      state: "posted",
      done_how: "the platform accepted it",
      done_at: now - (age + 8) * day,
      author: "owner",
      problems: [],
    },
    reading: {
      published: now - (age + 8) * day,
      days: 7,
      account: "a",
      offer: "fitting",
      format: "reel",
      delivery: "organic",
      source: "both",
      tag: "form-" + age,
      counts: {
        enquiries: 2,
        visits: 10,
        reach: 200,
        views: 1200,
        impressions: null,
        saves: 1,
        replies: 0,
        shares: null,
        ...changes,
      },
    },
  };
}

describe("Owner post readings", () => {
  it("keeps zero, missing, invalid counts and unavailable rates distinct", () => {
    expect(parseCount(" ")).toBeNull();
    expect(parseCount("0")).toBe(0);
    expect(parseCount("1,20,000")).toBe(120000);
    expect(parseCount("120,000")).toBe(120000);
    for (const bad of ["3.5", "-1", "1e5", "2,5", "9007199254740992", "=3+4"])
      expect(parseCount(bad)).toBeNaN();
    expect(rate(result(1, { saves: 0 }).reading, "saves")).toBe(0);
    expect(rate(result(1, { saves: null }).reading, "saves")).toBeNull();
    expect(rate(result(1, { reach: 0 }).reading, "saves")).toBeNull();
    expect(rate(result(1, { reach: null, views: 500 }).reading, "saves")).toBeNull();
  });

  it("refuses immature windows, wrong accounts, non-posts and incomplete or corrupt records", () => {
    const { post, reading } = result();
    expect(validReading(reading, post, now - day)).toBe(true);
    expect(validReading(reading, post, now - day - 1)).toBe(false);
    for (const change of [
      { tag: "" },
      { source: " " },
      { format: "" },
      { account: "Other" },
      { published: NaN },
      { counts: {} },
      { counts: { ...reading.counts, enquiries: -2 } },
      { counts: { ...reading.counts, views: "20" } },
    ])
      expect(validReading({ ...reading, ...change } as Reading, post, now)).toBe(false);
    for (const state of ["unknown", "draft", "failed", "sending", "needs_yes", "cancelled", "ready"] as const)
      expect(posted({ ...post, state })).toBe(false);
    expect(
      validReading(
        { ...reading, tag: "", counts: { ...reading.counts, enquiries: null, visits: null } },
        { ...post, state: "done" },
        now,
      ),
    ).toBe(true);
  });

  it("rejects contact details and free text, and preserves ambiguity across periods", () => {
    for (const bad of ["@name", "name@example.test", "shop9876543210", "https://example.test", "a b", ""])
      expect(businessCode(bad)).toBe(false);
    for (const code of ["pune", "shop-2", "सिलाई"]) expect(businessCode(code)).toBe(true);
    const row = result();
    expect(ambiguousTags([{ ...row, ambiguous: true }]).has(row.reading.tag)).toBe(true);
    expect(validReading({ ...row.reading, published: row.reading.published - day }, row.post, now)).toBe(
      false,
    );
  });

  it("keeps only the last five comparable earlier posts, never mixed distribution or another account", () => {
    const current = result();
    const sample = [91, 90, 5, 1, 4, 2, 3, 0, -1].map((age) => result(age));
    expect(matchingPosts(current, sample).map((p) => p.post.id)).toEqual(["1", "2", "3", "4", "5"]);
    expect(matchingPosts(current, [result(90), result(91)])).toEqual([result(90)]);
    const older = result(1);
    for (const change of [
      { workspace_id: "other" },
      { about_id: "other" },
      { channel: "x" },
      { connection_id: "b" },
      { ad: true },
    ])
      expect(matchingPosts(current, [{ ...older, post: { ...older.post, ...change } }])).toEqual([]);
    for (const change of [
      { account: "Shop B" },
      { days: 1 },
      { offer: "Quote" },
      { format: "story" },
      { delivery: "paid" },
      { delivery: "mixed" },
    ] as const)
      expect(matchingPosts(current, [{ ...older, reading: { ...older.reading, ...change } }])).toEqual([]);
    const mixed = { ...current, reading: { ...current.reading, delivery: "mixed" as const } };
    expect(matchingPosts(mixed, [{ ...older, reading: { ...older.reading, delivery: "mixed" } }])).toEqual(
      [],
    );
  });

  it("separates enquiries from attention, withholds leads for ties, gaps or reused tags", () => {
    const a = result(0, { views: 12000, enquiries: 2, saves: null });
    const b = result(1, { views: 1200, enquiries: 8, saves: 35 });
    const tags = ambiguousTags([a, b]);
    expect(highest([a, b], "views", tags)).toEqual(a);
    expect(highest([a, b], "enquiries", tags)).toEqual(b);
    expect(highest([a, b], "saves", tags)).toBeUndefined();
    expect(highest([a, b], "replies", tags)).toBeUndefined();
    expect(highest([b], "views", tags)).toBeUndefined();
    a.reading.tag = b.reading.tag;
    expect(highest([a, b], "enquiries", ambiguousTags([a, b]))).toBeUndefined();
  });

  it("gates the median per metric on five earlier readings and 200 reached on every post", () => {
    const current = result().reading;
    const previous = [9, 2, 1, 20, 3].map((saves, i) => result(i + 1, { saves }).reading);
    const tags = new Set<string>();
    expect(baseline(current, previous, "saves", tags)).toBe(3 / 200);
    expect(baseline(current, previous.slice(1), "saves", tags)).toBeNull();
    expect(baseline(result(0, { reach: 199 }).reading, previous, "saves", tags)).toBeNull();
    expect(baseline(current, previous, "visits", new Set([current.tag]))).toBeNull();
    previous[0]!.counts.saves = null;
    expect(baseline(current, previous, "saves", tags)).toBeNull();
    expect(baseline(current, previous, "visits", tags)).toBe(10 / 200);
    previous[0]!.counts.reach = 199;
    expect(baseline(current, previous, "visits", tags)).toBeNull();
  });
});
