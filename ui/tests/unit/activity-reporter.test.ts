import { expect, it, vi } from "vitest";
import type { Health } from "@/contracts";
import type { Engine } from "@/engine";
import { activityCounts, combineActivity, readActivity } from "@/features/settings/activity-reporter";
import { computerKey } from "@/features/settings/activity-computers";
import { readPreference } from "@/features/settings/activity-preference";

const health: Health = {
  version: "1",
  last_seq: 1,
  uncertain_receipts: 0,
  database: "ok",
  jobs: { running: 3, waiting: 2, queued: 5, failed: 9 },
  pending_approvals: 1,
};

it("counts queued and waiting only once and never mistakes unknown work for an idle computer", () => {
  const sample = activityCounts(health);
  expect(sample).toEqual({ running: 3, waiting: 7, approvals: 1 });
  const empty = activityCounts({ ...health, jobs: {}, pending_approvals: 0 });
  expect(combineActivity([empty], false)).toEqual({
    online: 1,
    unavailable: 0,
    running: 0,
    waiting: 0,
    approvals: 0,
  });
  expect(combineActivity([sample, undefined, sample], true)).toEqual({
    online: 2,
    unavailable: 1,
    running: 6,
    waiting: 14,
    approvals: 2,
  });
  expect(combineActivity([undefined], false)).toBeNull();
  expect(combineActivity([], false)).toBeNull();
  expect(combineActivity([], true)).toMatchObject({ online: 0, unavailable: 0 });
  for (const bad of [
    { database: "offline" },
    { jobs: null },
    { jobs: { queued: -1 } },
    { jobs: { running: null } },
    { jobs: { waiting: 1.5 } },
    { pending_approvals: undefined },
    { pending_approvals: 2 ** 32 },
  ])
    expect(activityCounts({ ...health, ...bad } as Health)).toBeUndefined();
});

it("confirms ownership on every reading before requesting cross-workspace counts", async () => {
  const call = vi
    .fn()
    .mockResolvedValueOnce({ role: "owner" })
    .mockResolvedValueOnce(health)
    .mockResolvedValueOnce({ role: "viewer" })
    .mockResolvedValueOnce({ role: "member" })
    .mockResolvedValueOnce({ role: "owner", workspaces: ["garden"] })
    .mockResolvedValueOnce({ role: "owner", may: [] });
  const read = () => readActivity({ call: call as Engine["call"] }, new AbortController().signal);
  expect(await read()).toEqual({ running: 3, waiting: 7, approvals: 1 });
  for (let i = 0; i < 4; i++) expect(await read()).toBeUndefined();
  expect(call.mock.calls.map(([op]) => op)).toEqual([
    "people.me",
    "system.health",
    "people.me",
    "people.me",
    "people.me",
    "people.me",
  ]);
});

it("binds a saved selection to the login, never a reused address, name or list position", async () => {
  const server = {
    id: "workshop.example",
    url: "https://workshop.example",
    token: "fictional",
    name: "Desk",
  };
  const filter = await computerKey(server);
  expect(await computerKey({ ...server, name: "Store" })).toEqual(filter);
  expect(await computerKey({ ...server, token: "replacement" })).not.toEqual(filter);
  expect(await computerKey({ ...server, url: "https://garden.example" })).not.toEqual(filter);
  const saved = { enabled: true, size: "large", filter, revision: 2 };
  expect(readPreference(saved)).toEqual(saved);
  for (const bad of ["unknown", { computer: [] }, { computer: Array(32).fill(256) }, null]) {
    expect(readPreference({ ...saved, filter: bad })).toBeUndefined();
  }
  expect(readPreference({ ...saved, revision: -1 })).toBeUndefined();
  expect(JSON.stringify(filter)).not.toMatch(/workshop|fictional|Desk/);
});
