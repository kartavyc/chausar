import { Download } from "lucide-react";
import { useState } from "react";
import type { Me, Workspace } from "@/contracts";
import {
  useAction,
  useCurrentServer,
  useEngine,
  useHas,
  useHasAll,
  useOp,
  useStatus,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, Facts, Section } from "@/kit";
import { DailyResources } from "./daily-resources";
import { DailyUsage } from "./daily-usage";
import { diagnostics, diagnosticRows, download } from "./reports";
import { SupportDraft } from "./support-draft";

export function Diagnostics() {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const status = useStatus();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const health = useHas("system.health");
  const resources = useHas("system.resources");
  const usage = useHas("usage.summary");
  if (
    status.state !== "online" ||
    me.error ||
    me.data?.role !== "owner" ||
    (me.data.workspaces && !me.data.workspaces.includes(workspace.id)) ||
    !(health || usage || resources)
  )
    return null;
  const scope = JSON.stringify([server.id, workspace.id, me.data.device_id]);
  return (
    <Section title={t("Diagnostics")}>
      {health && <SupportReport key={"health" + scope} workspace={workspace} owner={me.data} />}
      {usage && <DailyUsage key={"usage" + scope} />}
      {resources && <DailyResources key={"resources" + scope} owner={me.data} />}
    </Section>
  );
}

function SupportReport({ workspace, owner }: { workspace: Workspace; owner: Me }) {
  const [reviewing, review] = useState(false);
  const engine = useEngine();
  const status = useStatus();
  const canDraft = useHasAll(["agents.list", "conversations.create", "messages.send"]);
  const check = useAction("system.health", { quiet: true });
  const report = check.isSuccess ? diagnostics(check.data) : null;
  const rows = report && diagnosticRows(report);
  return (
    <div>
      <p className="mb-3 text-sm text-fg2">
        {t("The support report contains only the engine version, database check and failed-job status.")}
      </p>
      {rows && <Facts className="mb-3" rows={rows} />}
      {check.isError && (
        <p role="alert" className="mb-3 text-sm text-fail">
          {t("Could not check diagnostics. Try again.")}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          busy={check.isPending}
          onClick={() => {
            if (engine.getStatus() !== status) return;
            review(false);
            check.mutate({});
          }}
        >
          {report ? t("Check again") : t("Review diagnostics")}
        </Button>
        {report && (
          <>
            <Button icon={Download} onClick={() => engine.getStatus() === status && download(report)}>
              {t("Export diagnostics")}
            </Button>
            {canDraft && workspace.state === "active" && (
              <Button aria-expanded={reviewing} onClick={() => review(!reviewing)}>
                {t("Review with an agent")}
              </Button>
            )}
          </>
        )}
      </div>
      {rows && reviewing && canDraft && workspace.state === "active" && (
        <SupportDraft owner={owner} workspace={workspace.id} rows={rows} />
      )}
    </div>
  );
}
