import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Section, Switch, Waiting } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { SettingTarget } from "./target";

export function TeamIntegrationPolicy() {
  const query = useOp("devices.team_integration_policy", {}, { topics: ["devices", "mcp_servers"] });
  const save = useAction("devices.set_team_integration_policy", { onSuccess: () => void query.refetch() });
  const policy = query.data;
  const narrow = useNarrow();
  return (
    <Section title={narrow ? undefined : t("Team integration settings")}>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : policy === undefined ? (
        <Waiting />
      ) : policy === null ? (
        <p className="text-sm text-fg2">
          {t("Open a workspace in a saved team to change its integration settings.")}
        </p>
      ) : (
        <SettingTarget name="team-personal-integrations">
          <Switch
            label={t("Allow personal integrations")}
            hint={t(
              "Applies to personal tool servers, plugin connections and custom API tools in every workspace of this team. Turning it off keeps their saved settings. Shared offers still work.",
            )}
            checked={policy.allow_personal_integrations}
            disabled={save.isPending || query.isFetching}
            onChange={(allow_personal_integrations) =>
              save.mutate({ team_id: policy.team_id, allow_personal_integrations })
            }
          />
        </SettingTarget>
      )}
    </Section>
  );
}
