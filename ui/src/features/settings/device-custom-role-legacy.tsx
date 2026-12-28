import { useState } from "react";
import type { Agent, Device, Workspace } from "@/contracts";
import { useAction } from "@/engine";
import type { Input } from "@/engine/ops";
import { t } from "@/i18n";
import { Button, Dialog, Field, Select } from "@/kit";
import { effectiveRoleLevels, type RoleSet, roleRef } from "./device-custom-role-levels";
import { RoleReviewIssue, ScopeReview } from "./device-custom-role-review";

export function AssignLegacyRole({
  room,
  device,
  data,
  agents,
  close,
  afterSave,
  ready,
  stale,
  refresh,
}: {
  room: Workspace;
  device: Device;
  data: RoleSet;
  agents: Agent[];
  close: () => void;
  afterSave: () => void;
  ready: boolean;
  stale: boolean;
  refresh: () => void;
}) {
  const [choice, setChoice] = useState("");
  const [review, setReview] = useState<{ name?: string; input: Input<"devices.apply_custom_role"> }>();
  const save = useAction("devices.apply_custom_role", { onSuccess: afterSave, quiet: true });
  const current = data.roles.find((role) => role.id === data.assignments[device.id]);
  const [prior] = useState(current);
  const changed = stale || current?.id !== prior?.id || current?.revision !== prior?.revision;
  const chosen = data.roles.find((role) => role.id === choice);
  const options =
    device.role === "member"
      ? data.roles
          .filter((role) => role.id !== prior?.id)
          .map((role) => ({ value: role.id, label: role.name }))
      : [];
  if (prior) options.push({ value: "revoke", label: t("Revoke custom role") });
  return (
    <Dialog
      open
      title={review ? t("Review role change") : t("Change custom role for {name}", { name: device.name })}
      onOpenChange={(open) => !open && !save.isPending && close()}
      actions={
        review ? (
          <>
            <Button
              disabled={save.isPending || save.isError || changed}
              onClick={() => {
                save.reset();
                setReview(undefined);
              }}
            >
              {t("Back")}
            </Button>
            <Button
              kind={review.input.role ? "primary" : "danger"}
              busy={save.isPending}
              disabled={
                !ready ||
                changed ||
                save.isError ||
                (!!review.input.role && chosen?.revision !== review.input.role.revision)
              }
              onClick={() => save.mutate(review.input)}
            >
              {review.input.role ? t("Apply custom role") : t("Revoke custom role")}
            </Button>
          </>
        ) : (
          <Button
            kind="primary"
            disabled={!ready || changed || (!chosen && choice !== "revoke")}
            onClick={() =>
              setReview({
                name: chosen?.name,
                input: {
                  workspace_id: room.id,
                  device_id: device.id,
                  prior: prior ? roleRef(prior) : null,
                  role: chosen ? roleRef(chosen) : null,
                  reviewed_agents: effectiveRoleLevels(chosen ? [chosen] : [], device, room.id),
                },
              })
            }
          >
            {t("Review role change")}
          </Button>
        )
      }
    >
      <div className="space-y-3">
        <p className="text-sm text-fg2">
          {t("Workspace")} · {room.name}
        </p>
        {review ? (
          <>
            <p className="font-semibold">
              {device.name} · {review.name ?? t("Revoke custom role")}
            </p>
            <ScopeReview agents={agents} levels={review.input.reviewed_agents} />
            <p className="text-sm text-fg2">{t("This device reconnects with the access you save.")}</p>
          </>
        ) : (
          <Field label={t("Custom role")}>
            <Select
              value={choice}
              onChange={setChoice}
              placeholder={t("Choose a custom role")}
              options={options}
            />
          </Field>
        )}
        <RoleReviewIssue
          stale={changed || (!!review?.input.role && chosen?.revision !== review.input.role.revision)}
          error={save.error}
          refresh={refresh}
        />
      </div>
    </Dialog>
  );
}
