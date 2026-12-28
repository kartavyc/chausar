import { expect, it, vi } from "vitest";
import type { Profile } from "@/contracts";
import { namedDefaultForCopy } from "@/features/agents/copy-agent";

const source = { id: "agt_first", state: "active" as const, tools: ["browser.*"] };
const profile: Profile = {
  id: "bprof_desk",
  name: "Desk",
  kind: "named",
  agents: [source.id],
  created_at: 1,
  headless: true,
};
const saved = { choice: profile.id, available: true };
const signal = new AbortController().signal;

it("reviews only the granted default by ID and never requests an account, a new profile or a tab", async () => {
  const call = vi
    .fn()
    .mockResolvedValueOnce(saved)
    .mockResolvedValueOnce([{ ...profile, id: "other" }, profile]);
  expect(await namedDefaultForCopy(call, source, signal)).toEqual({ id: profile.id, name: profile.name });
  expect(call.mock.calls).toEqual([
    ["browser.profile_default", { agent: source.id }, signal],
    ["browser.profiles", {}, signal],
  ]);
});

it("skips browser reads for excluded tools and skips the profile list for personal, shared or revoked defaults", async () => {
  const call = vi.fn();
  expect(await namedDefaultForCopy(call, { ...source, tools: ["files.*"] }, signal)).toBeUndefined();
  expect(call).not.toHaveBeenCalled();
  for (const choice of ["own", "shared", profile.id]) {
    call.mockResolvedValueOnce({ choice, available: choice !== profile.id });
    expect(await namedDefaultForCopy(call, source, signal)).toBeUndefined();
  }
  expect(call.mock.calls.map(([op]) => op)).toEqual(Array(3).fill("browser.profile_default"));
});

it("does not offer a deleted, unnamed, ungranted, personal or full profile", async () => {
  for (const change of [
    { id: "replacement" },
    { name: "  \u200b " },
    { agents: ["other"] },
    { kind: "agent" },
    { agents: [source.id, ...Array.from({ length: 199 }, (_, i) => String(i))] },
  ]) {
    const call = vi
      .fn()
      .mockResolvedValueOnce(saved)
      .mockResolvedValueOnce([{ ...profile, ...change }]);
    expect(await namedDefaultForCopy(call, source, signal)).toBeUndefined();
  }
});
