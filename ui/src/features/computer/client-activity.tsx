import { useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import type { ClientWork, LinkedClient } from "@/contracts";
import { useCurrentServer, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { agentLabels, cleanName, skeleton } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import {
  Button,
  ErrorNote,
  IconButton,
  Load,
  Section,
  StateLabel,
  type StateWords,
  Time,
  Waiting,
} from "@/kit";

const states: StateWords = {
  active: ["working", "Working"],
  ended: ["done", "Ended"],
  stale: ["quiet", "No recent update"],
  waiting: ["quiet", "Waiting"],
};

function summary(file: ClientWork["file"]) {
  switch (file) {
    case "requested":
      return t("Asked for one local file");
    case "submitted":
      return t("One local file submitted");
    case "declined":
      return t("Local file request declined");
    case "expired":
      return t("Local file request expired");
    case "closed":
      return t("Local file request closed");
    default:
      return t("Direct chat");
  }
}

export function ClientActivity() {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const available = useHas("computer.client_activity");
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  if (!available || !online || me.error || !me.data?.host_owner) return null;
  return <Report key={JSON.stringify([server.id, ws.id])} />;
}

const privateText = /[\\/:@?#]/;

function activityLabels(byId: ReturnType<typeof useAgents>["byId"], workspace: string) {
  const visible = [...byId.values()]
    .filter(
      (a) =>
        a.workspace_id === workspace && !a.hidden && !privateText.test(a.name) && skeleton(cleanName(a.name)),
    )
    .map((a) => (a.role && privateText.test(a.role) ? { ...a, role: undefined } : a));
  const labels = agentLabels(visible, { always: true });
  return (id: string) => {
    const label = labels.get(id);
    if (!label) return t("Agent unavailable") + " · " + id.slice(-8);
    return byId.get(id)?.state === "archived" ? label + " · " + t("Archived") : label;
  };
}

function Report() {
  const ws = useWorkspace();
  const { byId } = useAgents();
  const agentLabel = activityLabels(byId, ws.id);
  const [pages, setPages] = useState<string[]>([]);
  const list = useOp(
    "computer.client_activity",
    { before: pages.at(-1) },
    {
      topics: ["devices", "agents", "conversations", "messages", "runs", "run_waits"],
      // Connections and the passage of time don't produce workspace events.
      every: 30_000,
    },
  );
  const { refetch, isFetchedAfterMount, isFetching } = list;
  // An inactive page may have missed a disconnect. Never present cached work
  // as current on return, or after a failed refresh.
  useEffect(() => {
    if (!isFetchedAfterMount && !isFetching) void refetch();
  }, [refetch, isFetchedAfterMount, isFetching]);

  return (
    <Section
      title={t("Work from linked devices")}
      aside={
        <IconButton
          label={t("Refresh linked device activity")}
          icon={RefreshCw}
          disabled={list.isFetching}
          onClick={() => void list.refetch()}
        />
      }
    >
      <p className="mb-3 text-sm text-fg2">
        <bdi className="font-medium">{cleanName(ws.name)}</bdi>
        {" · "}
        {t(
          "Direct chat requests updated in this workspace in the last 30 days. This shows work on the server and requests for local files. It does not track desktop activity.",
        )}
      </p>
      <p className="mb-3 text-sm text-fg2">
        {t("Match the device ID in Phones and computers. Open work shows no recent update after 10 minutes.")}
      </p>
      {list.error ? (
        <ErrorNote error={list.error} onRetry={() => void list.refetch()} />
      ) : !isFetchedAfterMount ? (
        <Waiting rows={2} />
      ) : (
        <Load query={list}>
          {(report) => (
            <>
              {report.clients.length ? (
                <ul className="divide-y divide-line">
                  {report.clients.map((client) => (
                    <Device key={client.device_id} client={client} agentLabel={agentLabel} />
                  ))}
                </ul>
              ) : (
                <p className="text-sm text-fg2">
                  {pages.length ? t("No more linked devices.") : t("No devices linked to this workspace.")}
                </p>
              )}
              <div className="mt-2 flex flex-wrap items-center gap-2 text-xs text-fg2">
                <span className="mr-auto">
                  {t("Last checked")} <Time at={report.checked_at} />
                </span>
                {pages.length > 0 && (
                  <Button size="sm" onClick={() => setPages((p) => p.slice(0, -1))}>
                    {t("Previous devices")}
                  </Button>
                )}
                {report.before && (
                  <Button size="sm" onClick={() => setPages([...pages, report.before!])}>
                    {t("More devices")}
                  </Button>
                )}
              </div>
            </>
          )}
        </Load>
      )}
    </Section>
  );
}

function Device({ client, agentLabel }: { client: LinkedClient; agentLabel: (id: string) => string }) {
  return (
    <li className="space-y-2 py-3">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3">
        <h3 className="break-words font-medium">
          {client.invitation && (
            <>
              <bdi>{cleanName(client.invitation)}</bdi>
              {" · "}
            </>
          )}
          <bdi>{t("Device {id}", { id: client.device_id.slice(-8) })}</bdi>
        </h3>
        <span className="text-sm text-fg2">
          {client.connected ? t("Connected to this server") : t("Disconnected from this server")}
        </span>
      </div>
      {client.work.length ? (
        <ul className="space-y-2">
          {client.work.map((work, i) => (
            <li key={i} className="flex flex-wrap items-center justify-between gap-2 text-sm">
              <div className="min-w-0 break-words">
                <bdi>{agentLabel(work.agent_id)}</bdi>
                <p className="text-fg2">{summary(work.file)}</p>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <StateLabel state={work.state} words={states} />
                <Time at={work.updated_at} className="text-xs text-fg2" />
              </div>
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-fg2">{t("No direct chat activity to show.")}</p>
      )}
      {client.more && <p className="text-xs text-fg2">{t("Showing five requests, with open work first.")}</p>}
    </li>
  );
}
