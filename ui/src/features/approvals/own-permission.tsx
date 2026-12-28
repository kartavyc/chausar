import type { Approval } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, type StateWords } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { OWN } from "./own-request";
import { asRecord } from "./payload";

const decisions = {
  approved: ["working", "Checking approval"],
  done: ["quiet", "Approval recorded"],
  failed: ["trouble", "Permission withheld"],
  declined: ["quiet", "Permission declined"],
  expired: ["quiet", "Permission request expired"],
  withdrawn: ["quiet", "Permission request cancelled"],
} satisfies Record<Exclude<Approval["state"], "pending">, StateWords[string]>;

const delivery = {
  waiting: ["working", "Sending permission"],
  withheld: ["trouble", "Permission withheld"],
  cancelled: ["quiet", "Permission delivery cancelled"],
  uncertain: ["needs", "Permission delivery uncertain"],
  sent: ["quiet", "Permission sent"],
} satisfies Record<string, StateWords[string]>;

type PermissionEvidence = { native_permission_delivery?: keyof typeof delivery | null };

const cancelledBeforeDelivery = (a: Pick<Approval, "state" | "result">) =>
  a.state === "failed" && asRecord(a.result).code === "cancelled";

/** The approved call validates the answer. The provider receives permission through a separate path. */
export function ownPermissionStanding(
  a: Pick<Approval, "tool" | "state" | "result"> & PermissionEvidence,
): StateWords[string] | undefined {
  if (a.tool !== OWN || a.state === "pending") return;
  const evidence = a.native_permission_delivery;
  if (evidence && (a.state === "done" || (a.state === "failed" && evidence !== "waiting")))
    return delivery[evidence];
  if (cancelledBeforeDelivery(a)) return ["quiet", "Permission delivery cancelled"];
  return decisions[a.state];
}

export function OwnPermissionOutcome({
  approval: a,
  compact,
}: {
  approval: Approval & PermissionEvidence;
  compact: boolean;
}) {
  const evidence = a.native_permission_delivery;
  if (a.state === "done" && (evidence === "sent" || evidence === "uncertain" || !evidence))
    return <RecordedApproval approval={a} compact={compact} />;
  if (a.state === "done" && evidence === "withheld")
    return <p className="mt-2 text-sm text-mute">{t("Chausar held back the permission reply.")}</p>;
  if (
    a.state === "withdrawn" ||
    a.state === "expired" ||
    evidence === "cancelled" ||
    cancelledBeforeDelivery(a)
  )
    return (
      <p className="mt-2 text-sm text-mute">
        {t("Ask the agent for a new permission request if you still need this action.")}
      </p>
    );
  return null;
}

function RecordedApproval({
  approval: a,
  compact,
}: {
  approval: Approval & PermissionEvidence;
  compact: boolean;
}) {
  const workspace = useWorkspace().id;
  const mayRead = useMay("runs.get");
  const actor = a.actor.kind === "agent" ? a.actor : undefined;
  const enabled = mayRead && actor !== undefined && a.workspace_id === workspace;
  const { data: run, error } = useOp("runs.get", { id: actor?.run_id ?? "" }, { enabled });
  const matches =
    enabled &&
    !error &&
    run &&
    run.workspace_id === a.workspace_id &&
    run.id === actor.run_id &&
    run.agent_id === actor.agent_id;
  // A run can contain several actions. Its recovery state cannot settle this particular request.
  const evidence = a.native_permission_delivery;
  const uncertain = !evidence && matches && run.state === "failed" && run.error?.code === "uncertain";
  return (
    <div className="mt-2 space-y-2 text-sm text-mute">
      {evidence === "uncertain" ? (
        <p role="status" className="text-wait-strong">
          {t("The permission may have reached the program. Check what happened before trying again.")}
        </p>
      ) : (
        <p>
          {evidence === "sent"
            ? t("Chausar sent the permission reply to the program. Check the run for tool activity.")
            : t("Permission delivery is unconfirmed. Check the run for tool activity.")}
        </p>
      )}
      {uncertain && (
        <p role="status" className="text-wait-strong">
          {t("The outcome of an action in this run is uncertain. Check what happened before trying again.")}
        </p>
      )}
      {compact && matches && (
        <Button size="sm" onClick={() => openPanel("run", run.id)}>
          {t("Open the run")}
        </Button>
      )}
    </div>
  );
}
