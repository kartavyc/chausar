import type { ApprovalDefaultMode, SetApprovalDefaults } from "@/contracts";
import { useAction, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Load, Section, Select } from "@/kit";

const labels: Record<ApprovalDefaultMode, string> = {
  standard: "Standard",
  ask_external: "Ask before sending or publishing",
  ask_changes: "Ask before changes too",
};

export function ApprovalDefaultsSection() {
  const supported = useHasAll(["permissions.approval_defaults", "permissions.set_approval_defaults"]);
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const workspace = useWorkspace();
  if (!supported || !online || me.error || me.data?.host_owner !== true) return null;
  return <Defaults key={workspace.id} workspaceId={workspace.id} />;
}

function Defaults({ workspaceId }: { workspaceId: string }) {
  const query = useOp("permissions.approval_defaults", {}, { topics: ["settings"] });
  const save = useAction("permissions.set_approval_defaults");
  const options = (Object.keys(labels) as ApprovalDefaultMode[]).map((value) => ({
    value,
    label: t(labels[value]),
  }));
  const disabled = save.isPending || query.isFetching;

  function change(update: Omit<SetApprovalDefaults, "workspace_id" | "revision">) {
    if (disabled || query.error || query.data?.workspace_id !== workspaceId) return;
    save.mutate(
      { workspace_id: workspaceId, revision: query.data.revision, ...update },
      { onSettled: () => void query.refetch() },
    );
  }

  return (
    <Section title={t("Approval defaults")}>
      <p className="max-w-prose text-sm text-fg2">
        {t(
          "Saved permission rules apply first. A matching rule can allow sending, publishing or changes without asking. Standard mode uses each agent’s existing autonomy. Agent limits still apply in every mode.",
        )}
      </p>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : (
        <Load query={query} rows={2}>
          {(defaults) =>
            defaults.workspace_id === workspaceId && (
              <div className="grid max-w-lg gap-4 pt-4">
                <Field
                  label={t("Account approval default")}
                  hint={t("Workspaces that follow this default pick up changes automatically.")}
                >
                  <Select
                    value={defaults.account}
                    options={options}
                    disabled={disabled}
                    onChange={(mode) => change({ action: "set_default", mode })}
                  />
                </Field>
                <div className="grid gap-2 border-t border-line pt-4">
                  {defaults.customized ? (
                    <Field label={t("Workspace approval mode")} hint={t("Customized for this workspace.")}>
                      <Select
                        value={defaults.effective}
                        options={options}
                        disabled={disabled}
                        onChange={(mode) => change({ action: "set_workspace", mode })}
                      />
                    </Field>
                  ) : (
                    <div>
                      <div className="font-medium">{t("Workspace approval mode")}</div>
                      <p>{t(labels[defaults.effective])}</p>
                      <p className="text-sm text-mute">{t("Following the account default.")}</p>
                    </div>
                  )}
                  <Button
                    size="sm"
                    className="justify-self-start"
                    disabled={disabled}
                    onClick={() => change({ action: defaults.customized ? "rejoin" : "customize" })}
                  >
                    {defaults.customized ? t("Use account default") : t("Customize this workspace")}
                  </Button>
                </div>
              </div>
            )
          }
        </Load>
      )}
    </Section>
  );
}
