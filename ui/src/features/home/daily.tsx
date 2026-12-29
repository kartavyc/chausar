import { Activity, MailOpen, RefreshCw } from "lucide-react";
import { useHasAll, useStatus, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, cx } from "@/kit";
import { showActivity } from "@/shell/layout";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import { checkHome } from "./checks";
import { headline, type Waiting } from "./headline";
import type { HomeActivity } from "./recent-chats";

const switcher = [
  "agents.list",
  "runs.list",
  "conversations.list",
  "conversations.get",
  "messages.list",
] as const;
const summaryLink =
  "inline-flex items-center gap-2 rounded text-base font-medium text-fg hover:text-accent-text hover:underline underline-offset-4 narrow:text-base";

export function Daily({
  activity,
  scheduled,
  checks,
  counts,
  fresh,
  continuing,
}: {
  activity: HomeActivity;
  scheduled: boolean;
  checks: Parameters<typeof checkHome>[0];
  counts: Waiting;
  fresh: boolean;
  continuing: boolean;
}) {
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const can = useCan();
  const canSwitch = useHasAll(switcher) && switcher.every(can);
  const {
    current: { runs, working, pending },
    unread,
    limited,
  } = activity;
  const state = checkHome([...checks, ...activity.checks]);
  const latest = unread[0];
  const quiet = !counts.needs && !counts.yours && !counts.next && !counts.aside;
  const live = online && ws.state === "active" && (working.length > 0 || latest);
  // An invalidated empty response cannot confirm there is nothing to do.
  const known = online && state.ready && !(quiet && !continuing && !fresh && state.refreshing);
  const title =
    quiet && (live || pending.length > 0 || scheduled)
      ? t("Today’s work")
      : !known
        ? state.failed || !online
          ? t("Today’s work")
          : t("Checking activity")
        : quiet && (limited || runs.data?.length === 50)
          ? t("Today’s work")
          : headline(counts, fresh, continuing);
  return (
    <div className={fresh ? "mb-6" : "mb-4"} aria-live="polite">
      <h2
        className={cx(
          "leading-snug font-semibold tracking-[-.035em] text-balance narrow:text-2xl",
          fresh ? "text-[2.25rem]" : "text-[1.75rem]",
        )}
      >
        {title}
      </h2>
      {live && (
        <div className="mt-1.5 flex flex-wrap items-center gap-x-4 gap-y-1">
          {working.length > 0 &&
            (canSwitch ? (
              <button type="button" className={summaryLink} aria-haspopup="dialog" onClick={showActivity}>
                <Activity size={18} className="text-accent-text" aria-hidden />
                {runs.data?.length === 50
                  ? t("Jobs running")
                  : tn(working.length, "1 job running", "{n} jobs running")}
              </button>
            ) : (
              <span className="text-fg2">{t("Working now")}</span>
            ))}
          {latest && (
            <Link
              to={"/chat/" + encodeURIComponent(latest.id)}
              className={summaryLink}
              title={t("Open the latest unread chat")}
            >
              <MailOpen size={17} className="text-accent-text" aria-hidden />
              {limited ? t("Unread chats") : tn(unread.length, "1 unread chat", "{n} unread chats")}
            </Link>
          )}
        </div>
      )}
      {!online ? (
        <p className="text-sm text-fg2">{t("Waiting to reconnect before checking your work.")}</p>
      ) : (
        state.failed && (
          <div role="status" className="mt-1 flex flex-wrap items-center gap-x-2 text-sm text-fg2">
            {t("Some work couldn’t be checked.")}
            <Button kind="ghost" size="sm" icon={RefreshCw} onClick={state.retry} busy={state.retrying}>
              {t("Check again")}
            </Button>
          </div>
        )
      )}
    </div>
  );
}
