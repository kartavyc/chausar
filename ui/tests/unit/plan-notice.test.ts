import { expect, it } from "vitest";
import { claimPlanNotice } from "@/features/billing/plan-notice";

it("counts distinct active days only once and offers one reminder per billing connection", () => {
  const saved = new Map<string, string>();
  const local = {
    getItem: (key: string) => saved.get(key) ?? null,
    setItem: (key: string, value: string) => saved.set(key, value),
  };
  const day = 86_400_000;
  for (let n = 1; n <= 13; n++) {
    expect(claimPlanNotice(local, "first", n * day)).toBe(false);
    expect(claimPlanNotice(local, "first", n * day + 1000)).toBe(false);
  }
  expect(claimPlanNotice(local, "first", 3 * day)).toBe(false);
  expect(claimPlanNotice(local, "first", 30 * day)).toBe(true);
  expect(claimPlanNotice(local, "second", 30 * day)).toBe(false);
  expect(claimPlanNotice(local, "first", 31 * day)).toBe(false);
  expect(claimPlanNotice(local, "first", 100 * day)).toBe(false);
});
