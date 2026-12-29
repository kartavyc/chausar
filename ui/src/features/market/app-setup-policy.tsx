import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Waiting } from "@/kit";

// Keep the policy outside the setup forms. Losing access unmounts the form,
// clears any entered keys and cancels a pending duplicate check.
export function useSetupPolicy() {
  const canReadPolicy = useHas("devices.team_integration_policy");
  const policy = useOp(
    "devices.team_integration_policy",
    {},
    {
      enabled: canReadPolicy,
      topics: ["devices", "mcp_servers"],
    },
  );
  if (!canReadPolicy || policy.error)
    return {
      notice: (
        <div role="alert">
          <p>{t("Could not check this workspace’s integration policy.")}</p>
          {canReadPolicy && <Button onClick={() => void policy.refetch()}>{t("Try again")}</Button>}
        </div>
      ),
    };
  // A workspace outside a saved team has a successful null policy.
  if (policy.isPending || policy.data === undefined) return { notice: <Waiting /> };
  if (policy.data?.allow_personal_integrations === false)
    return { notice: <p role="status">{t("Personal integrations are switched off for this team.")}</p> };

  return { refreshing: policy.isFetching };
}
