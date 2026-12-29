import { useId, useState } from "react";
import type { CleanupOutcome } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Time, Waiting } from "@/kit";
import { agentName, cleanText } from "./names";

const operation = "agents.removal_status";
type History = {
  provider_id: string;
  provider: string;
  account: string | null;
  previous_account: boolean;
  outcome: CleanupOutcome;
  requests: number;
};
type Entry = {
  name: string;
  seq: number;
  at: number;
  deleted_chats: number | null;
  kept_chats: number | null;
  stopping: boolean;
  folders: { retained: number; pending: number; failed: number; removed_or_absent: number; retry: string[] };
  history: History[];
};
type RemovalOps = {
  [operation]: {
    input: { before?: number | null; id?: string | null; reviewed?: string | null };
    output: { removed: Entry[]; chat_history: History[]; before: number | null };
  };
};
declare module "@/contracts" {
  interface Ops extends RemovalOps {}
}

function HistoryResults({ rows }: { rows: History[] }) {
  if (!rows.length) return null;
  const label: Record<CleanupOutcome, string> = {
    pending: t("Waiting for provider cleanup"),
    shared: t("Kept because another chat or agent uses it"),
    retained: t("A copy may remain"),
    archived: t("Archived, a copy remains"),
    deleted: t("Provider reported deletion"),
    failed: t("Deletion unconfirmed"),
  };
  return (
    <>
      <ul className="space-y-1">
        {rows.map(({ provider, provider_id, account, previous_account, outcome, requests }, index) => (
          <li key={JSON.stringify([provider_id, outcome, index])} className="wrap-anywhere">
            <bdi>{cleanText(provider)}</bdi>
            {previous_account ? (
              <span> · {t("Previous connection")}</span>
            ) : (
              account && (
                <span>
                  {" "}
                  · <bdi>{cleanText(account)}</bdi>
                </span>
              )
            )}
            {!account && provider !== provider_id && (
              <span className="text-mute">
                {" "}
                (<bdi>{cleanText(provider_id)}</bdi>)
              </span>
            )}
            {" · "}
            {label[outcome]}
            {requests > 1 && " · " + t("{n} requests", { n: requests })}
          </li>
        ))}
      </ul>
      {rows.some((row) => ["retained", "failed", "archived"].includes(row.outcome)) && (
        <p className="text-fg2">{t("Check the original provider account for any remaining copies.")}</p>
      )}
    </>
  );
}

function Removed({ entry, refresh }: { entry: Entry; refresh: () => void }) {
  const retry = useAction("jobs.retry", { quiet: true, onSuccess: refresh });
  const canRetry = useHas("jobs.retry");
  const { folders, stopping, history, deleted_chats, kept_chats } = entry;
  const job = folders.retry[0];
  return (
    <li className="space-y-1 py-3">
      <div className="flex flex-wrap items-baseline justify-between gap-1">
        <strong className="wrap-anywhere">
          <bdi>{agentName(entry)}</bdi>
        </strong>
        <Time at={entry.at} className="text-xs text-fg2" />
      </div>
      {deleted_chats != null && kept_chats != null && (
        <p>{t("Chats deleted {gone} · Chats kept {kept}", { gone: deleted_chats, kept: kept_chats })}</p>
      )}
      {stopping && <p className="text-wait-strong">{t("Some tracked work is still stopping.")}</p>}
      {folders.pending > 0 && (
        <p>{t("Temporary folders waiting for cleanup · {n}", { n: folders.pending })}</p>
      )}
      {folders.removed_or_absent > 0 && (
        <p>{t("Temporary folders removed or already gone · {n}", { n: folders.removed_or_absent })}</p>
      )}
      {folders.retained > 0 && (
        <p>
          {t("Folders kept because they contain files or could not be verified · {n}", {
            n: folders.retained,
          })}
        </p>
      )}
      {folders.failed > 0 && (
        <p className="text-wait-strong">{t("Folder cleanup unconfirmed · {n}", { n: folders.failed })}</p>
      )}
      {canRetry && job && (
        <Button size="sm" busy={retry.isPending} onClick={() => retry.mutate({ id: job })}>
          {t("Retry folder cleanup")}
        </Button>
      )}
      {retry.error && <ErrorNote error={retry.error} />}
      <HistoryResults rows={history} />
    </li>
  );
}

export function DeletionDetails({ review }: { review?: { id: string; reviewed: string } }) {
  const [before, setBefore] = useState<number>();
  const query = useOp(operation, review ?? { before }, { topics: ["jobs", "terminals", "runs"] });
  const data = query.error ? undefined : query.data;
  const refresh = () => void query.refetch();
  return (
    <div className="mt-2 space-y-2 text-sm">
      {query.error ? (
        <ErrorNote error={query.error} onRetry={refresh} />
      ) : !data ? (
        <Waiting />
      ) : (
        <>
          <div aria-live="polite">
            {data.removed.length ? (
              <>
                <h3 className="font-medium">{t("Deleted agents")}</h3>
                <ul className="divide-y divide-line">
                  {data.removed.map((entry) => (
                    <Removed key={entry.seq} entry={entry} refresh={refresh} />
                  ))}
                </ul>
                <p className="text-fg2">
                  {t("Workspace files and linked folders stay. Detached programs may keep running.")}
                </p>
              </>
            ) : (
              <p>{review ? t("No matching deletion is recorded yet.") : t("No agent deletions recorded.")}</p>
            )}
            {data.chat_history.length > 0 && (
              <>
                <h3 className="mt-3 font-medium">{t("Provider requests for cleared or deleted chats")}</h3>
                <HistoryResults rows={data.chat_history} />
              </>
            )}
          </div>
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={refresh} busy={query.isFetching}>
              {t("Refresh")}
            </Button>
            {before != null && (
              <Button size="sm" onClick={() => setBefore(undefined)}>
                {t("Most recent")}
              </Button>
            )}
            {data.before != null && (
              <Button size="sm" onClick={() => setBefore(data.before ?? undefined)}>
                {t("Older deletions")}
              </Button>
            )}
          </div>
        </>
      )}
    </div>
  );
}

export function RemovalHistory() {
  const [open, setOpen] = useState(false);
  const id = useId();
  if (!useHas(operation)) return null;
  return (
    <div className="mt-5">
      <Button kind="ghost" size="sm" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>
        {t("Deletion details")}
      </Button>
      <div id={id}>{open && <DeletionDetails />}</div>
    </div>
  );
}
