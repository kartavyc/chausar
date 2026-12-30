import { useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import type { ClientHistoryCursor, ClientWork, LinkedClient } from "@/contracts";
import { useCurrentServer, useEvents, useHas, useOp, useStatus, useWorkspace } from "@/engine";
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
  active: ["working", "Working on the server"],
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

// Keep the stable server cursor for paging. Within this page, bring live work
// above old receipts so a quiet computer cannot bury a busy one.
function priority(client: LinkedClient) {
  if (client.current?.some(({ work }) => work.state === "active")) return 0;
  return client.current?.length ? 1 : 2;
}

const topics = ["devices", "agents", "conversations", "messages", "runs", "run_waits"];

function Report() {
  const ws = useWorkspace();
  const { byId } = useAgents();
  const agentLabel = activityLabels(byId, ws.id);
  const [pages, setPages] = useState<string[]>([]);
  const [history, setHistory] = useState<ClientHistoryCursor[]>([]);
  const cursor = history.at(-1);
  const [revision, renew] = useState(0);
  const list = useOp(
    "computer.client_activity",
    { before: pages.at(-1), history: cursor },
    { topics, every: 15_000, revision: String(revision) },
  );
  const { refetch, isFetchedAfterMount, isFetching } = list;
  // An invalidation can reuse the very first in-flight read. Retire its key
  // if a newer event arrives, especially when a pairing has just been revoked.
  useEvents((event) => {
    if (event.workspace_id && event.workspace_id !== ws.id) return;
    if (event.topic === "devices" || (isFetching && topics.includes(event.topic))) renew((n) => n + 1);
  });
  useEffect(() => {
    if (!isFetchedAfterMount && !isFetching) void refetch();
  }, [refetch, isFetchedAfterMount, isFetching]);
  useEffect(() => {
    const fresh = () => renew((n) => n + 1);
    window.addEventListener("focus", fresh);
    // A stalled response must not leave a spinner saying an agent is working.
    const timeout = isFetching ? window.setTimeout(fresh, 15_000) : undefined;
    return () => {
      window.removeEventListener("focus", fresh);
      window.clearTimeout(timeout);
    };
  }, [isFetching]);

  function move(next: string[]) {
    setHistory([]);
    setPages(next);
  }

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
      <p className="mb-3 text-sm text-fg2 [overflow-wrap:anywhere]">
        <bdi className="font-medium">{cleanName(ws.name)}</bdi>
        {" · "}
        {t(
          "Last 30 days. Agents work on the server. Chat and file requests give them no control of linked devices.",
        )}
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
                  {report.clients
                    .toSorted((a, b) => priority(a) - priority(b))
                    .map((client) => (
                      <Device
                        key={client.device_id}
                        client={client}
                        checked={report.checked_at}
                        agentLabel={agentLabel}
                        back={
                          cursor?.device_id === client.device_id
                            ? () => setHistory(history.slice(0, -1))
                            : undefined
                        }
                        older={(next) =>
                          setHistory(cursor?.device_id === client.device_id ? [...history, next] : [next])
                        }
                      />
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
                  <Button size="sm" onClick={() => move(pages.slice(0, -1))}>
                    {t("Previous devices")}
                  </Button>
                )}
                {report.before && (
                  <Button size="sm" onClick={() => move([...pages, report.before!])}>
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

function Device({
  client,
  agentLabel,
  checked,
  back,
  older,
}: {
  client: LinkedClient;
  agentLabel: (id: string) => string;
  checked: number;
  back?: () => void;
  older: (cursor: ClientHistoryCursor) => void;
}) {
  const open = (work: ClientWork) => ["active", "waiting", "queued", "stale"].includes(work.state);
  // Older engines only have the five most recent rows.
  const current = client.current ?? client.work.filter(open).map((work) => ({ work, requests: 1 }));
  const recent = client.work.filter((work) => !open(work));
  const row = (work: ClientWork, i: number, requests = 1) => (
    <li key={i} className="flex min-w-0 flex-wrap items-center justify-between gap-x-3 gap-y-1 text-sm">
      <div className="min-w-0">
        <bdi>{agentLabel(work.agent_id)}</bdi>
        <p className="text-fg2">
          {summary(work.file)}
          {requests > 1 && <> · {t("{n} requests", { n: requests })}</>}
        </p>
      </div>
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <StateLabel state={work.state} words={states} />
        {work.updated_at > 0 && work.updated_at <= checked && (
          <span className="text-xs text-fg2">
            {open(work) && <>{t("Updated")} </>}
            <Time at={work.updated_at} />
          </span>
        )}
      </div>
    </li>
  );
  return (
    <li className="min-w-0 space-y-2 py-3 [overflow-wrap:anywhere]">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3">
        <h3 className="min-w-0 font-medium">
          {client.invitation && (
            <>
              <bdi>{cleanName(client.invitation)}</bdi>
              {" · "}
            </>
          )}
          <bdi>{t("Device {id}", { id: client.device_id.slice(-8) })}</bdi>
        </h3>
        <span className="text-sm text-fg2">
          {client.connected ? (
            t("Connected to this server")
          ) : (
            <>
              {t("Disconnected from this server")}
              {client.disconnected_at != null ? (
                <>
                  {" "}
                  · <Time at={client.disconnected_at} />
                </>
              ) : client.last_seen_at != null ? (
                <>
                  {" "}
                  · {t("Last seen")} <Time at={client.last_seen_at} />
                </>
              ) : null}
            </>
          )}
        </span>
      </div>
      {current.length > 0 && (
        <ul aria-label={t("Open requests")} className="space-y-2">
          {current.map(({ work, requests }, i) => row(work, i, requests))}
        </ul>
      )}
      {recent.length > 0 ? (
        <>
          <p className="text-xs font-medium text-fg2">{back ? t("Older activity") : t("Recent activity")}</p>
          <ul className="space-y-2">{recent.map((work, i) => row(work, i))}</ul>
        </>
      ) : back ? (
        <p className="text-sm text-fg2">{t("No older requests.")}</p>
      ) : !current.length ? (
        <p className="text-sm text-fg2">{t("No direct chat activity to show.")}</p>
      ) : null}
      {(back || client.older) && (
        <div className="flex flex-wrap justify-end gap-2">
          {back && (
            <Button size="sm" onClick={back}>
              {t("Newer activity")}
            </Button>
          )}
          {client.older && (
            <Button size="sm" onClick={() => older(client.older!)}>
              {t("Older activity")}
            </Button>
          )}
        </div>
      )}
    </li>
  );
}
