import { useEffect, useRef } from "react";
import type { Agent, Workspace } from "@/contracts";
import type { EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Waiting } from "@/kit";
import type { DeviceCustomRole } from "./device-custom-role-levels";
import { type RemovalReview, useRoleAction } from "./device-custom-role-operations";
import { RoleReviewIssue, ScopeReview } from "./device-custom-role-review";

export function RemoveRole({
  room,
  role,
  roles,
  agents,
  review,
  previewError,
  ready,
  stale,
  close,
  afterSave,
  refresh,
}: {
  room: Workspace;
  role: DeviceCustomRole;
  roles: DeviceCustomRole[];
  agents: Agent[];
  review?: RemovalReview;
  previewError: EngineError | null;
  ready: boolean;
  stale: boolean;
  close: () => void;
  afterSave: () => void;
  refresh: () => void;
}) {
  const save = useRoleAction("devices.remove_custom_role", { onSuccess: afterSave, quiet: true });
  const start = useRef<HTMLParagraphElement>(null);
  const names = new Map(roles.map(({ id, name }) => [id, name]));
  const changed =
    stale || (review !== undefined && (review.role.id !== role.id || review.role.revision !== role.revision));

  useEffect(() => {
    if (review) start.current?.focus();
  }, [review]);

  return (
    <Dialog
      open
      title={t("Review removal of {name}", { name: role.name })}
      onOpenChange={(open) => !open && !save.isPending && close()}
      actions={
        <>
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="danger"
            busy={save.isPending}
            disabled={!review || !ready || changed || save.isError}
            onClick={() => review && save.mutate({ workspace_id: room.id, preview: review })}
          >
            {t("Remove custom role")}
          </Button>
        </>
      }
    >
      <div className="space-y-3 wrap-anywhere">
        <p className="text-sm text-fg2">
          {t("Workspace")} · {room.name}
        </p>
        <RoleReviewIssue stale={changed} error={previewError ?? save.error} refresh={refresh} />
        {!review && !previewError && !changed && <Waiting rows={2} />}
        {review && (
          <>
            <p tabIndex={-1} ref={start}>
              {review.members.length
                ? t("Review what each device can do after this role is removed.")
                : t("No devices have this role.")}
            </p>
            {review.members.length > 0 && (
              <ul className="divide-y divide-line">
                {review.members.map((member) => (
                  <li key={member.device_id} className="space-y-2 py-3">
                    <h3 className="font-semibold">{member.device_name}</h3>
                    {member.active ? (
                      <>
                        {member.remaining_roles.length > 0 ? (
                          <div>
                            <p className="text-sm text-fg2">{t("Remaining roles")}</p>
                            <ul className="list-inside list-disc text-sm">
                              {member.remaining_roles.map((id) => (
                                <li key={id}>{names.get(id) ?? t("Unavailable role")}</li>
                              ))}
                            </ul>
                          </div>
                        ) : (
                          <p className="text-sm text-fg2">{t("No custom roles will remain.")}</p>
                        )}
                        <ScopeReview agents={agents} levels={member.after} before={member.before} />
                      </>
                    ) : (
                      <p className="text-sm text-fg2">
                        {t("This device no longer uses custom roles in this workspace.")}
                      </p>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
