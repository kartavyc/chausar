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

const cancelledBeforeDelivery = (a: Pick<Approval, "state" | "result">) =>
  a.state === "failed" && asRecord(a.result).code === "cancelled";

/** The approved call validates the answer. The provider receives permission through a separate path. */
export function ownPermissionStanding(
  a: Pick<Approval, "tool" | "state" | "result">,
): StateWords[string] | undefined {
  if (a.tool !== OWN || a.state === "pending") return;
  if (cancelledBeforeDelivery(a)) return ["quiet", "Permission delivery cancelled"];
  return decisions[a.state];
}

export function OwnPermissionOutcome({ approval: a, compact }: { approval: Approval; compact: boolean }) {
  if (a.state === "done") return <RecordedApproval approval={a} compact={compact} />;
  if (a.state === "withdrawn" || a.state === "expired" || cancelledBeforeDelivery(a))
    return (
      <p className="mt-2 text-sm text-mute">
        {t("Ask the agent for a new permission request if you still need this action.")}
      </p>
    );
  return null;
}

function RecordedApproval({ approval: a, compact }: { approval: Approval; compact: boolean }) {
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
  const uncertain = matches && run.state === "failed" && run.error?.code === "uncertain";
  return (
    <div className="mt-2 space-y-2 text-sm text-mute">
      <p>{t("Permission delivery is unconfirmed. Check the run for tool activity.")}</p>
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
