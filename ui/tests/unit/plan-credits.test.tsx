import { expect, test } from "vitest";
import { planCredits } from "@/features/ai/plan-credits";

const now = 8_000_000;
const full = { name: "5 hours", used_percent: 100, resets_at: now + 1, credits_available: true };
const account = {
  id: "codex",
  kind: "program" as const,
  custom: false,
  connected: true,
  state: "ready" as const,
  checked_at: now,
  limits: [full],
};

test("only the active account plan can report credit availability", () => {
  expect(planCredits(account, now)).toBe(true);
  const named = { ...account, id: "codex_second", custom: true, codex_account: true };
  expect(planCredits(named, now)).toBe(true);
  expect(planCredits({ ...named, works_here: false }, now)).toBeUndefined();
  expect(planCredits({ ...account, limits: [{ ...full, credits_available: false }] }, now)).toBe(false);
  expect(planCredits({ ...account, id: "other" }, now)).toBeUndefined();
  expect(planCredits({ ...account, kind: "api" }, now)).toBeUndefined();
  expect(planCredits({ ...account, custom: true }, now)).toBeUndefined();
  expect(planCredits({ ...account, connected: false }, now)).toBeUndefined();
  expect(planCredits({ ...account, works_here: false }, now)).toBeUndefined();
  expect(planCredits({ ...account, state: "needs_sign_in" }, now)).toBeUndefined();
});

test("do not infer credits from a full model bucket, conflicting, expired or absent evidence", () => {
  for (const limits of [
    [
      { ...full, used_percent: 99 },
      { ...full, name: "Separate", credits_available: null },
    ],
    [full, { ...full, credits_available: false }],
    [{ ...full, resets_at: now }],
    [{ ...full, resets_at: null }],
    [{ ...full, resets_at: Number.MAX_SAFE_INTEGER }],
    [],
  ])
    expect(planCredits({ ...account, limits }, now)).toBeUndefined();
  for (const checked_at of [null, now + 1, now - 3_600_000]) {
    expect(planCredits({ ...account, checked_at }, now)).toBeUndefined();
  }
});
