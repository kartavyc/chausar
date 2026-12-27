import { Inbox, RefreshCw } from "lucide-react";
import type { ConnectionBrief, ConnectorCard, GmailSyncStatus } from "@/contracts";
import { type Output, useAction, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Time, full, useNow } from "@/kit";
import { useOwner } from "@/shell/role";
import { useAppAccess } from "./app-access";

/** A provider tool can answer a chat request without giving Chausar a
 * mailbox to monitor. Only the direct poll reports a successful check. */
export function GmailSync({
  card,
  setup,
  manage,
  empty = false,
}: {
  card: ConnectorCard;
  setup: () => void;
  manage?: () => void;
  empty?: boolean;
}) {
  const workspace = useWorkspace();
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const access = useAppAccess();
  const linked = access.ready("gmail", servers.data ?? []);
  const active = card.connections.filter((c) => c.state !== "removed");
  const known = active.some((c) => !!c.account);
  const supported = useHas("connections.gmail_status");
  const sync = useOp(
    "connections.gmail_status",
    {},
    { topics: ["connections"], enabled: known, every: 60000 },
  );
  if (empty && !linked && !active.length) return null;
  return (
    <section
      aria-label={t("Gmail inbox sync")}
      className="min-w-0 w-full space-y-3 rounded-xl border border-line bg-surface p-3 text-left"
    >
      <div className="flex items-center gap-2">
        <Inbox size={16} aria-hidden className="shrink-0 text-fg2" />
        <h3 className="font-medium">{t("Gmail inbox sync")}</h3>
      </div>
      {active.length === 0 ? (
        <div className="space-y-3">
          <p className="text-sm text-fg2">
            {linked
              ? t("Gmail is linked for chat. New messages won’t appear in Inbox until you set up sync.")
              : t("A chat connection alone won’t bring new mail into Inbox.")}
          </p>
          <p className="text-sm text-fg2 wrap-anywhere">
            {t(
              "Direct Google sign-in brings new mail into {name}. People with Inbox access here can read it.",
              { name: workspace.name },
            )}
          </p>
          <Button size="sm" onClick={setup} kind={linked ? "primary" : "plain"}>
            {t("Set up Gmail sync")}
          </Button>
        </div>
      ) : (
        <>
          {active.map((c) => (
            <Mailbox
              key={workspace.id + ":" + c.id}
              account={c}
              name={card.name}
              check={sync.data?.find((row) => row.connection_id === c.id)}
              known={supported && !sync.error}
              refresh={() => void sync.refetch()}
            />
          ))}
          {manage && (
            <Button size="sm" onClick={manage}>
              {t("Manage Gmail")}
            </Button>
          )}
        </>
      )}
    </section>
  );
}

function Mailbox({
  account,
  name,
  check,
  known,
  refresh,
}: {
  account: ConnectionBrief;
  name: string;
  check?: GmailSyncStatus;
  known: boolean;
  refresh: () => void;
}) {
  const canCheck = useHas("connections.gmail_check");
  const owner = useOwner();
  const online = useStatus().state === "online";
  const manual = useAction("connections.gmail_check", { quiet: true });
  const now = useNow(!!check?.retry_at);
  const pause = check?.retry_at && check.retry_at > now ? check.retry_at : null;
  const label = account.account || account.label;
  const ready =
    account.account &&
    !account.orphaned &&
    (account.state === "ready" || account.state === "needs_attention");
  const report = manual.data;
  // A newer automatic check supersedes a failure from this window.
  const failed =
    (check?.checked_at ?? 0) > manual.submittedAt ||
    (manual.error?.code === "rate_limited" && check?.retry_at && !pause)
      ? null
      : manual.error;
  const why = !online
    ? t("Reconnect to Chausar to check Gmail.")
    : pause
      ? t("Gmail paused checks until {time}.", { time: full(pause) })
      : null;
  return (
    <div
      className="min-w-0 space-y-2 text-sm [&+[role=group]]:border-t [&+[role=group]]:border-line [&+[role=group]]:pt-3"
      role="group"
      aria-label={label}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0 flex-[1_1_12rem] space-y-1">
          {(account.account || account.label !== name) && <p className="break-all font-medium">{label}</p>}
          <p className="text-fg2">
            {account.state === "signing_in" ? (
              t("Finish Google sign-in to start sync.")
            ) : !ready ? (
              t("Review this account before relying on Inbox.")
            ) : !known ? (
              t("Couldn’t confirm the last inbox check.")
            ) : !check?.checked_at ? (
              t("Waiting for the first inbox check.")
            ) : (
              <>
                {check.delayed
                  ? t("Sync delayed. Last checked")
                  : report?.more && report.checked_at === check.checked_at
                    ? t("Last complete check")
                    : t("Inbox checked")}{" "}
                <Time at={check.checked_at} />
              </>
            )}
          </p>
        </div>
        {owner && ready && canCheck && (
          <Button
            size="sm"
            icon={RefreshCw}
            busy={manual.isPending}
            aria-label={t("Check now for {account}", { account: label })}
            why={why}
            onClick={() => manual.mutate({ id: account.id }, { onSettled: refresh })}
          >
            {t("Check now")}
          </Button>
        )}
      </div>
      {ready && (
        <div role="status" aria-live="polite" className="text-fg2 empty:hidden">
          {why ??
            (manual.isPending ? (
              t("Checking Gmail…")
            ) : failed ? (
              failed.code === "auth_required" ? (
                t("Sign in to Gmail again to resume inbox checks.")
              ) : failed.code === "conflict" ? (
                t("Another check or account change interrupted this one. Check again shortly.")
              ) : failed.code === "rate_limited" ? (
                t("Gmail asked us to wait. Check again later.")
              ) : (
                t("Couldn’t confirm this check. Review the connection and try again.")
              )
            ) : report?.connection_id === account.id &&
              (!check?.checked_at || !report.checked_at || check.checked_at <= report.checked_at) ? (
              <CheckResult result={report} />
            ) : null)}
        </div>
      )}
      {check?.gap_at && (
        <div className="rounded-lg bg-wash p-2 text-fg2">
          <p className="font-medium">
            {t("Gmail history restarted")} <Time at={check.gap_at} />
          </p>
          <p>{t("Some older messages may be missing. Check Gmail for mail before the restart.")}</p>
        </div>
      )}
      {!!check?.unavailable_at && check.unavailable > 0 && (
        <div className="rounded-lg bg-wash p-2 text-fg2">
          <p className="font-medium">
            {check.unavailable === 1
              ? t("One message unavailable")
              : t("{count} messages unavailable", { count: check.unavailable })}
          </p>
          <p>
            {t("First noticed {time}. Check Gmail for missing mail.", { time: full(check.unavailable_at) })}
          </p>
        </div>
      )}
    </div>
  );
}

function CheckResult({ result }: { result: Output<"connections.gmail_check"> }) {
  if (result.started) return t("Sync started. Only mail arriving from now on will be added.");
  return (
    <>
      {result.new_messages === 0
        ? t("No messages added in this check.")
        : result.new_messages === 1
          ? t("Added one new message.")
          : t("Added {count} new messages.", { count: result.new_messages })}
      {result.duplicates > 0 &&
        " " +
          (result.duplicates === 1
            ? t("Skipped one duplicate.")
            : t("Skipped {count} duplicates.", { count: result.duplicates }))}
      {result.unavailable > 0 &&
        " " +
          (result.unavailable === 1
            ? t("One message was unavailable.")
            : t("{count} messages were unavailable.", { count: result.unavailable }))}
      {result.more && " " + t("Checking the rest in the background.")}
    </>
  );
}
