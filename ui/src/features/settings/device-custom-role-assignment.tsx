import { useEffect, useRef, useState } from "react";
import type { Agent, Device, Workspace } from "@/contracts";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog } from "@/kit";
import {
  assignedRoleIds,
  type DeviceCustomRole,
  effectiveRoleLevels,
  ordinaryAgentLevels,
  type RoleLevels,
  type RoleRef,
  type RoleSet,
  roleRef,
  rolesById,
  sameAssignmentTarget,
} from "./device-custom-role-levels";
import { type ApplyRoleSet, useRoleAction } from "./device-custom-role-operations";
import { RoleReviewIssue, ScopeReview } from "./device-custom-role-review";

function agentIdentity(agents: Agent[]) {
  return JSON.stringify(agents.map(({ id, name }) => [id, name]).toSorted());
}

function refsMatch(roles: DeviceCustomRole[], refs: RoleRef[]) {
  const current = rolesById(
    roles,
    refs.map(({ id }) => id),
  ).map(roleRef);
  return JSON.stringify(current) === JSON.stringify(refs);
}

export function AssignRoleSet({
  room,
  device,
  currentDevice,
  data,
  agents,
  ready,
  close,
  refresh,
  afterSave,
}: {
  room: Workspace;
  device: Device;
  currentDevice: Device | undefined;
  data: RoleSet;
  agents: Agent[];
  ready: boolean;
  close: () => void;
  refresh: () => void;
  afterSave: () => void;
}) {
  const [prior] = useState(() => assignedRoleIds(data, device.id)?.toSorted());
  const [priorRoles] = useState(() => rolesById(data.roles, prior ?? []));
  const [chosen, setChosen] = useState(prior ?? []);
  const [review, setReview] = useState<{
    input: ApplyRoleSet;
    before: RoleLevels;
    agents: string;
    names: string[];
  }>();
  const heading = useRef<HTMLHeadingElement>(null);
  const picker = useRef<HTMLFieldSetElement>(null);
  const save = useRoleAction("devices.apply_custom_roles", { quiet: true, onSuccess: afterSave });

  const nextRoles = rolesById(data.roles, chosen);
  const currentIds = assignedRoleIds(data, device.id)?.toSorted();
  const stale =
    !sameAssignmentTarget(device, currentDevice, room.id) ||
    JSON.stringify(prior) !== JSON.stringify(currentIds) ||
    priorRoles.length !== (prior?.length ?? 0) ||
    !refsMatch(data.roles, priorRoles.map(roleRef)) ||
    (review !== undefined &&
      (!refsMatch(data.roles, review.input.roles) || review.agents !== agentIdentity(agents)));
  const changed = !prior || JSON.stringify(chosen) !== JSON.stringify(prior);
  const viewer = device.role === "viewer";
  const revoke = (viewer ? [] : chosen).length === 0;

  useEffect(() => {
    if (review) heading.current?.focus();
    else picker.current?.focus({ preventScroll: true });
  }, [review]);

  function reviewChange() {
    const roles = viewer ? [] : nextRoles;
    setReview({
      input: {
        workspace_id: room.id,
        device_id: device.id,
        prior: prior ? priorRoles.map(roleRef) : null,
        roles: roles.map(roleRef),
        reviewed_agents: effectiveRoleLevels(roles, device, room.id),
      },
      before: prior
        ? effectiveRoleLevels(priorRoles, device, room.id)
        : ordinaryAgentLevels(agents, device, room.id),
      agents: agentIdentity(agents),
      names: roles.map(({ name }) => name),
    });
  }

  return (
    <Dialog
      open
      title={review ? t("Review role change") : t("Change custom role for {name}", { name: device.name })}
      onOpenChange={(open) => !open && !save.isPending && close()}
      actions={
        review ? (
          <>
            <Button
              disabled={save.isPending || save.isError || stale}
              onClick={() => {
                save.reset();
                setReview(undefined);
              }}
            >
              {t("Back")}
            </Button>
            <Button
              kind={revoke ? "danger" : "primary"}
              busy={save.isPending}
              disabled={!ready || stale || save.isError}
              onClick={() => save.mutate(review.input)}
            >
              {revoke ? (prior ? t("Revoke custom role") : t("Close agent access")) : t("Apply custom roles")}
            </Button>
          </>
        ) : (
          <Button
            kind="primary"
            disabled={!ready || stale || (!viewer && !changed) || nextRoles.length !== chosen.length}
            onClick={reviewChange}
          >
            {t("Review role change")}
          </Button>
        )
      }
    >
      <div className="space-y-3 wrap-anywhere">
        <p className="text-sm text-fg2">
          {t("Workspace")} · {room.name}
        </p>
        <RoleReviewIssue stale={stale} error={save.error} refresh={refresh} />
        {review ? (
          <>
            <h3 ref={heading} tabIndex={-1} className="font-semibold">
              {t("Agent access for {name}", { name: device.name })}
            </h3>
            {review.names.length > 0 && (
              <div>
                <p className="text-sm text-fg2">{t("Assigned roles after this change")}</p>
                <ul className="list-inside list-disc text-sm">
                  {review.names.map((name) => (
                    <li key={name}>{name}</li>
                  ))}
                </ul>
              </div>
            )}
            <ScopeReview agents={agents} levels={review.input.reviewed_agents} before={review.before} />
            <p className="text-sm text-fg2">{t("This device reconnects with the access you save.")}</p>
          </>
        ) : (
          <fieldset ref={picker} tabIndex={-1} disabled={stale} className="min-w-0 space-y-2">
            <legend className="font-medium">{t("Custom roles")}</legend>
            {viewer ? (
              <p>{t("You can revoke all custom roles for this viewer device.")}</p>
            ) : (
              <>
                <p className="text-sm text-fg2">
                  {t("Each agent gets the highest level from these roles, up to the device limit.")}
                </p>
                {!prior && chosen.length === 0 && (
                  <p className="text-sm text-fg2">
                    {t("Leave all roles unchecked to hide every agent, including new ones.")}
                  </p>
                )}
                <div className="grid gap-2">
                  {data.roles.map(({ id, name }) => (
                    <Checkbox
                      key={id}
                      label={name}
                      checked={chosen.includes(id)}
                      disabled={stale}
                      onChange={(checked) =>
                        setChosen((ids) =>
                          checked ? [...ids, id].toSorted() : ids.filter((item) => item !== id),
                        )
                      }
                    />
                  ))}
                </div>
              </>
            )}
          </fieldset>
        )}
      </div>
    </Dialog>
  );
}
