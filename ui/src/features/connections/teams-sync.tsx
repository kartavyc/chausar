import type { Connection } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Load, Section, Time } from "@/kit";
import "./teams-contracts";

export function TeamsSync() {
  const supported = useHasAll(["connections.teams_sync_status", "connections.teams_sync_set"]);
  const accounts = useOp("connections.list", { connector: "teams" }, { enabled: supported });
  const workspace = useWorkspace();
  if (!supported) return null;
  return (
    <Section title={t("Teams inbox sync")}>
      <p className="text-sm text-fg2">
        {t(
          "Only new one-to-one text messages from your organisation appear in {workspace}. People with Inbox access can read them.",
          { workspace: workspace.name },
        )}
      </p>
      <p className="text-sm text-fg2">
        {t(
          "Use a work or school account with Microsoft Teams access. Personal Microsoft accounts are unsupported.",
        )}
      </p>
      {(accounts.data ?? [])
        .filter((row) => row.account?.id && !row.orphaned)
        .map((row) => (
          <TeamsAccount key={row.id} row={row} />
        ))}
    </Section>
  );
}

function TeamsAccount({ row }: { row: Connection }) {
  const status = useOp("connections.teams_sync_status", { id: row.id }, { topics: ["connections"] });
  const set = useAction("connections.teams_sync_set", { onSuccess: () => void status.refetch() });
  return (
    <div className="space-y-2 rounded-xl border border-line p-3">
      <p className="wrap-anywhere font-medium">{row.account?.email ?? row.label}</p>
      <Load query={status}>
        {({ enabled, checked_at }) => (
          <>
            <p className="text-sm text-fg2">
              {enabled ? t("Teams inbox sync is on.") : t("Teams inbox sync is off.")}{" "}
              {enabled && checked_at != null && <Time at={checked_at} />}
            </p>
            <Button
              size="sm"
              busy={set.isPending}
              disabled={(!enabled && row.state !== "ready") || !row.account?.id}
              onClick={() => {
                if (row.account?.id)
                  set.mutate({ id: row.id, account_id: row.account.id, enabled: !enabled });
              }}
            >
              {enabled ? t("Switch off Teams inbox sync") : t("Switch on Teams inbox sync")}
            </Button>
          </>
        )}
      </Load>
    </div>
  );
}
