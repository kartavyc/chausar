import { expect, test } from "vitest";
import type { Agent, Conversation, Provider } from "@/contracts";
import { chatAccount, nextPlanCheck, railWindows } from "@/shell/rail-plan";

const now = Date.UTC(2026, 11, 30);
const short = { name: "5 hours", window_minutes: 300, used_percent: 100, resets_at: now + 1 };
const week = { name: "Weekly", window_minutes: 10080, used_percent: 25.5, resets_at: now + 86400000 };
const p: Provider = {
  id: "codex",
  name: "Codex",
  kind: "program",
  connected: true,
  custom: false,
  default: true,
  state: "ready",
  models: [],
  limits: [week, short],
  checked_at: now,
  continuity: {
    revision: "review",
    account_revision: "login",
    in_use: false,
    waiting: false,
    backup: false,
    expires_soon: false,
  },
};

test("use actual durations, retain a full window until its reset and retire the week at the freshness boundary", () => {
  expect(railWindows(p, now).map((w) => [w.minutes, w.left])).toEqual([
    [300, 0],
    [10080, 74.5],
  ]);
  expect(railWindows(p, now + 1).map((w) => w.minutes)).toEqual([10080]);
  expect(railWindows(p, now + 3_600_000)).toEqual([]);
  expect(
    railWindows({ ...p, limits: [{ ...short, window_minutes: 90, resets_at: null }] }, now),
  ).toMatchObject([{ minutes: 90, reset: null }]);
  for (const override of [
    { connected: false },
    { works_here: false },
    { state: "unhealthy" as const },
    { checked_at: now + 1 },
    { checked_at: null },
    { limits: [{ ...short, window_minutes: null }] },
    { limits: [{ ...short, used_percent: -1 }] },
    { limits: [{ ...short, used_percent: 101 }] },
    { limits: [{ ...short, resets_at: Number.MAX_SAFE_INTEGER }] },
    { limits: [short, { ...short, used_percent: 0 }] },
  ])
    expect(railWindows({ ...p, ...override }, now)).toEqual([]);
});

test("only eligible Codex readings schedule a check, once per reset or after five minutes", () => {
  expect(nextPlanCheck(p, now)).toBe(now + 1);
  expect(nextPlanCheck({ ...p, checked_at: now + 1 }, now + 1)).toBe(now + 300001);
  const named = { ...p, id: "studio", custom: true, codex_account: true };
  expect(nextPlanCheck(named, now)).toBe(now + 1);
  for (const override of [
    { custom: true },
    { kind: "api" as const },
    { id: "claude" },
    { id: "other" },
    { limits: [] },
    { works_here: false },
    { state: "needs_sign_in" as const },
    { connected: false },
    { continuity: null },
    { checked_at: now + 1 },
    { checked_at: null },
  ])
    expect(nextPlanCheck({ ...p, ...override }, now)).toBeUndefined();
});

test("observe the current chat without substituting a default for another login or a mixed team", () => {
  const agent = { id: "lead", provider_id: "studio", workspace_id: "ws" } as Agent;
  const chat = { agent_ids: ["lead"], workspace_id: "ws" } as Conversation;
  expect(chatAccount(chat, [agent], "codex")).toBe("studio");
  const chosen = { ...chat, choice: { provider_id: "other" } };
  expect(chatAccount(chosen, [agent], "codex")).toBe("other");
  expect(chatAccount(chosen, [{ ...agent, required_ai: { provider_id: "required" } }], "codex")).toBe(
    "required",
  );
  expect(chatAccount(chat, [{ ...agent, workspace_id: "other" }], "codex")).toBeUndefined();
  expect(
    chatAccount(
      { ...chat, agent_ids: ["lead", "writer"] },
      [agent, { ...agent, id: "writer", provider_id: null }],
      "codex",
    ),
  ).toBeUndefined();
});

test("show a fresh Codex subscription reading before a first reply, without starting a check", () => {
  const untested: Provider = { ...p, state: "unhealthy", fix: { kind: "test", label: "Test" } };
  expect(railWindows(untested, now).map((w) => w.left)).toEqual([0, 74.5]);
  expect(nextPlanCheck(untested, now)).toBeUndefined();
  expect(railWindows({ ...untested, id: "other" }, now)).toEqual([]);
  expect(railWindows({ ...untested, works_here: false }, now)).toEqual([]);
  expect(railWindows(untested, now + 3_600_000)).toEqual([]);
});
