import type { Agent, AgentLevel, Device } from "@/contracts";
import type { Output } from "@/engine/ops";

export type RoleSet = Omit<Output<"devices.custom_roles">, "assignment_sets"> & {
  /** Older engines only supply the single-role projection. */
  assignment_sets?: Record<string, string[]>;
};

export type DeviceCustomRole = RoleSet["roles"][number];
export type RoleLevels = DeviceCustomRole["agents"];
export type RoleRef = Pick<DeviceCustomRole, "id" | "revision">;

const strength: Record<AgentLevel, number> = { none: 0, view: 1, chat: 2, manage: 3 };

export function roleRef({ id, revision }: DeviceCustomRole): RoleRef {
  return { id, revision };
}

/** Undefined means ordinary device access. An empty set keeps agent access closed. */
export function assignedRoleIds(data: RoleSet, deviceId: string): string[] | undefined {
  if (data.assignment_sets) {
    return Object.hasOwn(data.assignment_sets, deviceId) ? data.assignment_sets[deviceId] : undefined;
  }
  if (!Object.hasOwn(data.assignments, deviceId)) return undefined;
  const id = data.assignments[deviceId];
  return id ? [id] : [];
}

export function rolesById(roles: DeviceCustomRole[], ids: string[]): DeviceCustomRole[] {
  const byId = new Map(roles.map((role) => [role.id, role]));
  return ids.toSorted().flatMap((id) => {
    const role = byId.get(id);
    return role ? [role] : [];
  });
}

export function canAssignRoles(device: Device, workspace: string) {
  return (
    device.revoked_at == null &&
    device.role !== "owner" &&
    !device.directory_managed &&
    device.platform !== "Chrome panel" &&
    (device.workspaces?.includes(workspace) ?? true)
  );
}

function withinDeviceLimits(levels: Iterable<[string, AgentLevel]>, device: Device, workspace: string) {
  const limits = device.agents?.[workspace];
  const ceiling = device.role === "viewer" ? "view" : "manage";
  const allowed = new Map<string, AgentLevel>();
  for (const [id, wanted] of levels) {
    const manual = limits ? (limits[id] ?? "none") : ceiling;
    const limit = strength[manual] < strength[ceiling] ? manual : ceiling;
    const level = strength[wanted] < strength[limit] ? wanted : limit;
    if (level !== "none") allowed.set(id, level);
  }
  return Object.fromEntries(allowed);
}

export function effectiveRoleLevels(
  roles: DeviceCustomRole[],
  device: Device,
  workspace: string,
): RoleLevels {
  const highest = new Map<string, AgentLevel>();
  for (const role of roles) {
    for (const [id, level] of Object.entries(role.agents)) {
      if (strength[level] > strength[highest.get(id) ?? "none"]) highest.set(id, level);
    }
  }
  return withinDeviceLimits(highest, device, workspace);
}

export function ordinaryAgentLevels(
  agents: Pick<Agent, "id">[],
  device: Device,
  workspace: string,
): RoleLevels {
  return withinDeviceLimits(
    agents.map(({ id }) => [id, "manage"]),
    device,
    workspace,
  );
}

export function sameAssignmentTarget(before: Device, after: Device | undefined, workspace: string) {
  if (!after || before.id !== after.id || before.name !== after.name || before.role !== after.role)
    return false;
  if (!canAssignRoles(after, workspace)) return false;
  const oldLimits = before.agents?.[workspace];
  const newLimits = after.agents?.[workspace];
  if (!oldLimits || !newLimits) return oldLimits === newLimits;
  return (
    Object.keys(oldLimits).length === Object.keys(newLimits).length &&
    Object.entries(oldLimits).every(([id, level]) => Object.hasOwn(newLimits, id) && newLimits[id] === level)
  );
}
