import { expect, it } from "vitest";
import { initialTeamChoices } from "@/features/connections/team-tools";
import type { McpTeamToolPolicy } from "@/contracts";

const policy: McpTeamToolPolicy = {
  team_id: "team",
  id: "offer",
  title: "Desk",
  version: "v1",
  tools: [
    { name: "read", definition: "read-1" },
    { name: "post", definition: "post-1" },
  ],
  selected: null,
};
it("starts the full fixed offer with its exact tool definitions", () => {
  expect(initialTeamChoices(policy)).toEqual(policy.tools);
});
it("preserves an empty or narrower selection including an earlier definition", () => {
  expect(initialTeamChoices({ ...policy, selected: [] })).toEqual([]);
  const selected = [{ name: "read", definition: "read-0" }];
  expect(initialTeamChoices({ ...policy, selected })).toEqual(selected);
});
