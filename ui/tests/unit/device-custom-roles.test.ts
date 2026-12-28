import { describe, expect, it } from "vitest";
import type { Device } from "@/contracts";
import {
  assignedRoleIds,
  type DeviceCustomRole,
  effectiveRoleLevels,
  ordinaryAgentLevels,
  type RoleLevels,
  type RoleSet,
  rolesById,
  sameAssignmentTarget,
} from "@/features/settings/device-custom-role-levels";

const room = "sample-studio";
const device: Device = {
  id: "tablet",
  name: "Sample tablet",
  created_at: 0,
  live: 0,
  before_choosing: false,
  role: "member",
  workspaces: [room],
};
const role = (id: string, agents: RoleLevels): DeviceCustomRole => ({ id, name: id, revision: 1, agents });
const producer = role("producer", { editing: "manage", notes: "view", budget: "chat" });
const reviewer = role("reviewer", { editing: "view", notes: "chat", schedule: "manage", budget: "none" });

describe("custom role levels", () => {
  it("takes the strongest grant for each agent regardless of role order", () => {
    const expected = { editing: "manage", notes: "chat", budget: "chat", schedule: "manage" };
    expect(effectiveRoleLevels([producer, reviewer], device, room)).toEqual(expected);
    expect(effectiveRoleLevels([reviewer, producer], device, room)).toEqual(expected);
  });

  it("bounds the combined grants by the limits in the selected workspace", () => {
    const limited: Device = {
      ...device,
      agents: { [room]: { editing: "chat", notes: "manage", budget: "none", extra: "manage" }, other: {} },
    };
    expect(effectiveRoleLevels([producer, reviewer], limited, room)).toEqual({
      editing: "chat",
      notes: "chat",
    });
    expect(effectiveRoleLevels([producer, reviewer], limited, "other")).toEqual({});
  });

  it("keeps surviving grants and closes access after removing the last role", () => {
    expect(effectiveRoleLevels([reviewer], device, room)).toEqual({
      editing: "view",
      notes: "chat",
      schedule: "manage",
    });
    expect(effectiveRoleLevels([], device, room)).toEqual({});
    expect(ordinaryAgentLevels([{ id: "editing" }, { id: "new" }], device, room)).toEqual({
      editing: "manage",
      new: "manage",
    });
  });

  it("shows the existing viewer and manual ceilings separately from assigned grants", () => {
    const viewer: Device = { ...device, role: "viewer", agents: { [room]: { editing: "manage" } } };
    expect(effectiveRoleLevels([producer, reviewer], viewer, room)).toEqual({ editing: "view" });
    expect(ordinaryAgentLevels([{ id: "editing" }, { id: "new" }], viewer, room)).toEqual({
      editing: "view",
    });
  });
});

describe("custom role assignment state", () => {
  it("reads the full set without falling back to the lossy legacy projection", () => {
    const modern: RoleSet = {
      roles: [reviewer, producer],
      assignments: { tablet: null, once: "producer" },
      assignment_sets: { tablet: ["producer", "reviewer"], revoked: [] },
    };
    expect(assignedRoleIds(modern, "tablet")).toEqual(["producer", "reviewer"]);
    expect(assignedRoleIds(modern, "revoked")).toEqual([]);
    expect(assignedRoleIds(modern, "once")).toBeUndefined();
    expect(assignedRoleIds(modern, "constructor")).toBeUndefined();
    expect(rolesById(modern.roles, ["reviewer", "producer"])).toEqual([producer, reviewer]);
  });

  it("preserves single-role, never-assigned and revoked states for older engines", () => {
    const legacy: RoleSet = { roles: [producer], assignments: { tablet: "producer", revoked: null } };
    expect(assignedRoleIds(legacy, "tablet")).toEqual(["producer"]);
    expect(assignedRoleIds(legacy, "revoked")).toEqual([]);
    expect(assignedRoleIds(legacy, "untouched")).toBeUndefined();
  });

  it("invalidates reviews when the target is revoked, loses the workspace, or changes its ceiling", () => {
    expect(sameAssignmentTarget(device, { ...device, live: 3 }, room)).toBe(true);
    expect(sameAssignmentTarget(device, { ...device, revoked_at: 1 }, room)).toBe(false);
    expect(sameAssignmentTarget(device, { ...device, role: "viewer" }, room)).toBe(false);
    expect(sameAssignmentTarget(device, { ...device, directory_managed: true }, room)).toBe(false);
    expect(sameAssignmentTarget(device, { ...device, workspaces: [] }, room)).toBe(false);
    expect(sameAssignmentTarget(device, { ...device, agents: { [room]: {} } }, room)).toBe(false);
    expect(sameAssignmentTarget(device, { ...device, agents: { other: {} } }, room)).toBe(true);
    expect(sameAssignmentTarget(device, undefined, room)).toBe(false);
  });
});
