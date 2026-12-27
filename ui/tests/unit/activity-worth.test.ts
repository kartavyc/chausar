import { describe, expect, it } from "vitest";
import type { Event } from "@/contracts";
import { worthShowing } from "@/features/activity/words";

const e = (topic: string, kind: string, actor: string, data: object = {}): Event => ({
  seq: 1,
  topic,
  kind,
  entity_id: "x",
  data,
  actor,
  at: 0,
});

describe("the activity log on a first start", () => {
  it("leaves out how the engine keeps itself", () => {
    expect(worthShowing(e("usage", "recorded", "system"))).toBe(false);
    expect(worthShowing(e("jobs", "created", "system:jobs"))).toBe(false);
    expect(worthShowing(e("skill_versions", "state", "system", { to: "current" }))).toBe(false);
    expect(worthShowing(e("skills", "state", "system", { to: "active" }))).toBe(false);
    expect(worthShowing(e("briefing_sends", "state", "system:jobs", { to: "nothing" }))).toBe(false);
  });
  it("keeps what a person, an agent or a workflow did, and briefings that went out", () => {
    expect(worthShowing(e("skills", "updated", "owner", { name: "Enquiry reply" }))).toBe(true);
    expect(worthShowing(e("skills", "updated", "agent:agt_1"))).toBe(true);
    expect(worthShowing(e("briefing_sends", "state", "system:jobs", { to: "sent" }))).toBe(true);
    expect(worthShowing(e("workspaces", "created", "system", { name: "Personal" }))).toBe(true);
  });
});
