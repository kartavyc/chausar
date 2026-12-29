import { useQuery } from "@tanstack/react-query";
import { CalendarClock, ListChecks, RefreshCw } from "lucide-react";
import { useState } from "react";
import type { BriefingTimesView, Insight } from "@/contracts";
import { opQuery, useEngine, useHas, useStatus, useWorkspace } from "@/engine";
import { settingPath } from "@/features/settings/targets";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Input, Status, Waiting, clock, cx, date, money } from "@/kit";
import { useOwner } from "@/shell/role";
import { openPanel } from "@/shell/panel";
import { Link, go } from "@/shell/router";
import { CheckStep, Evidence } from "./next";
import { recordPlace } from "./places";

// This is a read of saved findings, never insights.scan (which can ask an agent).
// Only open the larger list on demand. The engine caps each result at 500.
const limit = 500;
const page = 10;
const financial = new Set([
  "overdue_invoice",
  "unbilled_work",
  "revenue_drop",
  "unusual_spending",
  "unused_service",
]);
const waiting = new Set([
  "unanswered",
  "stalled_deal",
  "commitment_due",
  "stuck_work",
  "approval_expiring",
  "repeat_buyer_due",
]);
const groups = {
  all: (i: Insight) => i.state === "open" || i.state === "review",
  high: (i: Insight) => i.severity === "high",
  money: (i: Insight) => !!i.worth || financial.has(i.kind),
  waiting: (i: Insight) => waiting.has(i.kind),
};
type Group = keyof typeof groups;

export function WorkReview({ fresh }: { fresh: boolean }) {
  const owner = useOwner();
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const supported = useHas("insights.list");
  if (!owner || !online || !supported || ws.state !== "active") return null;
  return <ReviewButton key={ws.id} fresh={fresh} />;
}

function ReviewButton({ fresh }: { fresh: boolean }) {
  const [show, set] = useState(false);
  // The empty-workspace check can finish before today's tasks and findings.
  // Keep an open review mounted while Home decides which sections to show.
  if (fresh && !show) return null;
  return (
    <>
      <Button icon={ListChecks} aria-haspopup="dialog" onClick={() => set(true)}>
        {t("Review work")}
      </Button>
      {show && <Review close={() => set(false)} />}
    </>
  );
}

function Review({ close }: { close: () => void }) {
  const ws = useWorkspace();
  const engine = useEngine();
  const hasTimes = useHas("briefings.settings");
  const list = useQuery({
    ...opQuery(engine, ws.id, "insights.list", { states: ["open", "review"], limit }),
    refetchOnMount: "always",
  });
  const times = useQuery({
    ...opQuery(engine, ws.id, "briefings.settings", {}, ["briefings"]),
    enabled: hasTimes,
    refetchOnMount: "always",
  });
  const [group, select] = useState<Group>("all");
  const [query, search] = useState("");
  const [count, show] = useState(page);
  const current = list.isSuccess && list.isFetchedAfterMount;
  const rows = current ? list.data : [];
  const needle = query.trim().toLowerCase();
  const filtered = rows.filter(
    (i) =>
      !needle ||
      [said(i.title), said(i.body), i.worth?.currency].some((text) => text?.toLowerCase().includes(needle)),
  );
  const matches = filtered.filter(groups[group]);
  const labels = { all: t("All"), high: t("High priority"), money: t("Money"), waiting: t("Follow-ups") };
  return (
    <Dialog
      open
      title={t("Review work")}
      width="lg"
      onOpenChange={(v) => !v && close()}
      about={
        <span className="wrap-anywhere">
          {ws.name} · {ws.timezone}
        </span>
      }
      actions={
        <>
          <p className="mr-auto text-sm text-mute" role="status">
            {current &&
              t("List refreshed at {time}", { time: clock(list.dataUpdatedAt, { timeZone: ws.timezone }) })}
          </p>
          <Button
            icon={RefreshCw}
            busy={list.isFetching || times.isFetching}
            onClick={() => {
              void list.refetch();
              if (hasTimes) void times.refetch();
            }}
          >
            {t("Refresh work list")}
          </Button>
        </>
      }
    >
      {hasTimes &&
        times.isFetchedAfterMount &&
        (times.error ? (
          <ErrorNote error={times.error} />
        ) : (
          times.data && <Schedule times={times.data} close={close} />
        ))}
      {list.error ? (
        <ErrorNote error={list.error} />
      ) : !current ? (
        <Waiting />
      ) : (
        <>
          <div className="space-y-3">
            <Input
              type="search"
              aria-label={t("Search open findings")}
              placeholder={t("Search open findings")}
              value={query}
              onChange={(e) => {
                search(e.target.value);
                show(page);
              }}
            />
            <div className="grid grid-cols-4 gap-2 narrow:grid-cols-2">
              {(Object.keys(groups) as Group[]).map((g) => (
                <button
                  key={g}
                  type="button"
                  aria-pressed={group === g}
                  className={cx(
                    "flex items-center justify-between gap-1 rounded-lg border p-2.5 text-left text-sm font-medium",
                    group === g
                      ? "border-accent bg-accent-soft text-accent-text"
                      : "border-line hover:bg-hover",
                  )}
                  onClick={() => {
                    select(g);
                    show(page);
                  }}
                >
                  {labels[g]}
                  <span className="nums text-base font-semibold">{filtered.filter(groups[g]).length}</span>
                </button>
              ))}
            </div>
            <p className="text-sm text-mute">
              {rows.length === limit
                ? t("Showing the first 500 open findings. Search and counts cover those only.")
                : t("Saved findings only. Refreshing reads the list without running AI.")}
            </p>
          </div>
          {!matches.length ? (
            <p role="status" className="py-6 text-center text-fg2">
              {rows.length
                ? t("No findings match these filters.")
                : t("No open findings for this workspace.")}
            </p>
          ) : (
            <ul className="mt-3 divide-y divide-line border-t border-line">
              {matches.slice(0, count).map((i) => (
                <li key={i.id} className="space-y-1.5 py-4 wrap-anywhere">
                  <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                    <h3 className="font-semibold">{said(i.title)}</h3>
                    {i.worth &&
                      /^[A-Z]{3}$/.test(i.worth.currency) &&
                      Number.isSafeInteger(i.worth.minor) && (
                        <span className="nums font-semibold">
                          {money(i.worth)}{" "}
                          <span className="text-sm font-medium text-mute">{i.worth.currency}</span>
                        </span>
                      )}
                  </div>
                  <p className="whitespace-pre-line text-fg2">{said(i.body)}</p>
                  {i.state === "review" && <CheckStep i={i} close={close} />}
                  <div className="flex flex-wrap items-center gap-2">
                    {groups.high(i) && <Status tone="needs">{t("High priority")}</Status>}
                    <span className="mr-auto text-sm text-mute">
                      {t("Found {date}", { date: date(i.created_at, { timeZone: ws.timezone, year: true }) })}
                    </span>
                    <Records item={i} close={close} />
                  </div>
                </li>
              ))}
            </ul>
          )}
          {matches.length > count && (
            <Button onClick={() => show(count + page)}>
              {tn(Math.min(matches.length - count, page), "Show 1 more", "Show {n} more")}
            </Button>
          )}
        </>
      )}
    </Dialog>
  );
}

function Schedule({ times, close }: { times: BriefingTimesView; close: () => void }) {
  const change = useHas("briefings.settings_save");
  const schedules = [
    times.morning && t("Morning at {time}", { time: times.morning_at }),
    times.evening && t("Evening at {time}", { time: times.evening_at }),
  ].filter(Boolean);
  return (
    <div className="mb-3 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg bg-inner px-3 py-2 text-sm">
      <CalendarClock aria-hidden size={18} className="text-fg2 narrow:hidden" />
      <div className="min-w-0 flex-1 basis-48">
        <p className="font-medium">{t("Briefing schedule")}</p>
        <p className="text-fg2">
          {schedules.length ? schedules.join(" · ") : t("Scheduled briefings are off")}
          {times.quiet_from !== times.quiet_to &&
            " · " + t("Quiet hours {from}–{to}", { from: times.quiet_from, to: times.quiet_to })}
        </p>
      </div>
      {change && (
        <Button asChild size="sm">
          <Link to={settingPath("briefing")} onClick={close}>
            {t("Briefing settings")}
          </Link>
        </Button>
      )}
    </div>
  );
}

// Navigate from evidence, never run a suggested operation. A finding can propose
// an external action such as sending a reminder, or stopping an active job.
function Records({ item, close }: { item: Insight; close: () => void }) {
  const ids = [...new Set(item.evidence)];
  const first = ids[0];
  if (!first) return null;
  const dashboard = first.startsWith("dsh_") && item.kind === "dashboard_alert";
  const place = recordPlace(first);
  const label = (() => {
    if (first.startsWith("thr_")) return t("Open conversation");
    if (first.startsWith("wfr_")) return t("Open workflow run");
    if (first.startsWith("wch_")) return t("Watch settings");
    if (dashboard) return t("Open dashboard");
    switch (place.panel) {
      case "task":
        return t("Open task");
      case "approval":
        return t("Open request");
      case "customer":
        return t("Open customer");
      case "invoice":
        return t("Open invoice");
      case "run":
        return t("Open run");
      default:
        return t("Open source record");
    }
  })();
  const route = first.startsWith("thr_")
    ? "/inbox?t=" + encodeURIComponent(first)
    : first.startsWith("wfr_")
      ? "/workflows/runs/" + encodeURIComponent(first)
      : dashboard
        ? "/dashboards/" + encodeURIComponent(first)
        : place.to;
  return (
    <>
      <Button
        size="sm"
        onClick={() => {
          close();
          if (route) go(route);
          else if (place.panel) openPanel(place.panel, first);
        }}
      >
        {label}
      </Button>
      {ids.length > 1 && !dashboard && <Evidence ids={ids} onOpen={close} />}
    </>
  );
}
