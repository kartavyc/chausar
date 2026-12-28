import type { UseMutationResult } from "@tanstack/react-query";
import type { Done } from "@/contracts";
import { type EngineError, useAction } from "@/engine";
import type { DeviceCustomRole, RoleLevels, RoleRef } from "./device-custom-role-levels";

export type ApplyRoleSet = {
  workspace_id: string;
  device_id: string;
  prior: RoleRef[] | null;
  roles: RoleRef[];
  reviewed_agents: RoleLevels;
};

export type RemovalReview = {
  role: DeviceCustomRole;
  members: {
    device_id: string;
    device_name: string;
    active: boolean;
    remaining_roles: string[];
    before: RoleLevels;
    after: RoleLevels;
  }[];
};

type RoleOperations = {
  "devices.apply_custom_roles": { input: ApplyRoleSet; output: Done };
  "devices.preview_remove_custom_role": {
    input: { workspace_id: string; review: RoleRef };
    output: RemovalReview;
  };
  "devices.remove_custom_role": { input: { workspace_id: string; preview: RemovalReview }; output: Done };
};

// These operations share the normal engine hooks. The generated contract is refreshed separately.
export const useRoleAction = useAction as unknown as <Name extends keyof RoleOperations>(
  name: Name,
  options?: { quiet?: boolean; onSuccess?: (output: RoleOperations[Name]["output"]) => void },
) => UseMutationResult<RoleOperations[Name]["output"], EngineError, RoleOperations[Name]["input"]>;
