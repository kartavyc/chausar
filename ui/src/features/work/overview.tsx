import { CheckCircle2, Circle, CircleAlert, CircleDashed, Clock3, History, LoaderCircle } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { TaskPage } from "@/contracts";
import { useCall, useCurrentServer, useEvents, useHas, useStatus, useWorkspace } from "@/engine";
import { useMay } from "@/shell/role";
import { t, tn } from "@/i18n";
import { Button, Dialog, List, Row, StateLabel, clock, count, cx, date, duration, useNow } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { dayReader, shift } from "@/features/routines/week-days";
import { acrossPages, dates, elapsed, measure, rows, type Bucket, type Dates } from "./overview-data";
import { taskWords } from "./words";

type Items = NonNullable<ReturnType<typeof rows>>;
type Scope = { workspace: string; agent?: string };
type Snapshot = Items | "busy" | "error" | "changed" | "limit";

export function WorkOverview({ page, agent }: { page: TaskPage; agent?: string }) {
  const ws = useWorkspace();
  const server = useCurrentServer();
  const online = useStatus().state === "online";
  const now = useNow();
  const today = useMemo(() => dayReader(ws.timezone)(now), [ws.timezone, now]);
  const period = useMemo(() => dates(today, ws.timezone), [today, ws.timezone]);
  const scope = useMemo(() => ({ workspace: ws.id, agent }), [ws.id, agent]);
  const first = useMemo(() => rows(page, scope), [page, scope]);
  if (!online || !first?.length) return null;
  const key = JSON.stringify([server.id, ws.id, ws.timezone, today, agent]);
  return page.more ? (
    <More key={key} scope={scope} period={period} />
  ) : (
    <Summary key={key} tasks={first} period={period} />
  );
}

function More({ scope, period }: { scope: Scope; period: Dates }) {
  const [snapshot, set] = useState<Snapshot>();
  const call = useCall();
  const request = useRef<AbortController | null>(null);
  const invalidate = () => {
    request.current?.abort();
    set((old) => (old ? "changed" : undefined));
  };
  // Any change to a task, even off the first page, can shift later offsets.
  // A manual refresh re-reads from page zero. The original search can still
  // deliver its older page afterward, so only new events invalidate that scan.
  useEvents((event) => {
    if (event.topic === "tasks" && event.workspace_id === scope.workspace) invalidate();
  });
  useEffect(() => () => request.current?.abort(), [call]);

  async function load() {
    request.current?.abort();
    const controller = new AbortController();
    request.current = controller;
    set("busy");
    try {
      const items = await acrossPages(scope, period, (offset) =>
        call("tasks.board", { agent_id: scope.agent, focus: "all", offset }, controller.signal),
      );
      if (!controller.signal.aborted) set(items);
    } catch {
      if (!controller.signal.aborted) set("error");
    }
  }
  if (Array.isArray(snapshot)) return <Summary tasks={snapshot} period={period} />;
  const busy = snapshot === "busy";
  return (
    <div className="mt-3 flex flex-wrap items-center gap-2 rounded-lg bg-inner px-3 py-2">
      <p role="status" className="min-w-36 flex-1 text-sm text-fg2">
        {snapshot === "limit"
          ? t("Over 1,000 tasks to check. No partial totals shown.")
          : snapshot === "changed"
            ? t("The board changed. Refresh to see the latest totals.")
            : snapshot === "error"
              ? t("Couldn’t check every page. No totals shown.")
              : busy
                ? t("Checking open tasks and the last 14 days…")
                : t("The 7-day overview needs tasks from more than one page.")}
      </p>
      {busy ? (
        <Button
          size="sm"
          onClick={() => {
            request.current?.abort();
            set(undefined);
          }}
        >
          {t("Cancel")}
        </Button>
      ) : (
        <Button size="sm" onClick={load}>
          {snapshot ? t("Refresh overview") : t("Load overview")}
        </Button>
      )}
    </div>
  );
}

function span(start: number, end: number) {
  const zone = { timeZone: "UTC" };
  return date(start, zone) + " – " + date(end, zone);
}
function spent(ms: number | null) {
  if (ms == null) return "–";
  return ms < 1000 ? t("Under 1 s") : duration(ms);
}

type Focus = Bucket | "median";
function Summary({ tasks, period }: { tasks: Items; period: Dates }) {
  const { groups, median, daily, undated } = useMemo(() => measure(tasks, period), [tasks, period]);
  const peak = Math.max(...daily);
  const [focus, choose] = useState<Focus>();
  const recent = span(period.start, period.today);
  const prior = span(period.prior, shift(period.start, -1));
  const labels = {
    recent: t("Marked done"),
    prior: t("Previous 7 days"),
    median: t("Typical time"),
    todo: t("To do"),
    working: t("Working"),
    waiting: t("Waiting"),
    blocked: t("Blocked"),
  };
  const metric = (key: Focus, Icon: typeof Clock3) => {
    const length = groups[key === "median" ? "recent" : key].length;
    return (
      <button
        type="button"
        key={key}
        aria-haspopup="dialog"
        onClick={() => choose(key)}
        className="flex min-w-0 flex-wrap items-center gap-x-2 rounded-md px-1.5 py-1 text-left hover:bg-hover"
      >
        <span className="flex min-w-0 items-center gap-1.5 text-sm wrap-anywhere text-fg2">
          <Icon
            className={cx("hidden shrink-0 @xl:block", !!length && key === "blocked" && "text-fail")}
            size={14}
            aria-hidden
          />
          <span>{labels[key]}</span>
        </span>
        <span
          className={cx(
            "nums max-w-full text-base font-semibold wrap-anywhere",
            !!length && key === "blocked" && "text-fail",
          )}
        >
          {key === "median" ? spent(median) : count(length)}
        </span>
      </button>
    );
  };
  return (
    <section aria-label={t("Task overview")} className="mt-3 @container">
      <div className="space-y-1 border-b border-line pb-3">
        <div className="grid items-center @2xl:grid-cols-[12rem_minmax(0,1fr)]">
          <h2 className="text-sm font-medium">
            {t("Right now")} <span className="font-normal text-fg2 wrap-anywhere">· {period.zone}</span>
          </h2>
          <div className="grid grid-cols-2 @sm:grid-cols-4">
            {metric("blocked", CircleAlert)}
            {metric("todo", Circle)}
            {metric("working", LoaderCircle)}
            {metric("waiting", CircleDashed)}
          </div>
        </div>
        <div className="grid items-center @2xl:grid-cols-[12rem_minmax(0,1fr)]">
          <div className="flex flex-wrap items-center gap-x-2">
            <h2 className="text-sm font-medium">
              {t("Last 7 days")} <span className="font-normal text-fg2">· {recent}</span>
            </h2>
            {peak > 0 && (
              <span
                role="img"
                aria-label={t("Marked done each day · {counts}", { counts: daily.join(", ") })}
                className="flex h-4 items-end gap-0.5"
              >
                {daily.map((n, i) => (
                  <span
                    key={i}
                    className={cx("w-1.5 rounded-xs", n ? "bg-accent" : "bg-line-strong")}
                    style={{ height: n ? Math.max(3, Math.round((n * 16) / peak)) : 1 }}
                    title={date(shift(period.start, i), { timeZone: "UTC" }) + " · " + n}
                  />
                ))}
              </span>
            )}
          </div>
          <div className="grid grid-cols-3">
            {metric("recent", CheckCircle2)}
            {metric("prior", History)}
            {metric("median", Clock3)}
          </div>
        </div>
      </div>
      {undated && <p className="mt-1 text-xs text-fg2">{t("Tasks without a finish date are excluded.")}</p>}
      {focus && (
        <Review
          title={labels[focus]}
          median={median}
          focus={focus}
          tasks={groups[focus === "median" ? "recent" : focus]}
          days={focus === "prior" ? prior : recent}
          timeZone={period.zone}
          close={() => choose(undefined)}
        />
      )}
    </section>
  );
}

function Review({
  title,
  focus,
  median,
  tasks,
  days,
  timeZone,
  close,
}: {
  title: string;
  focus: Focus;
  median: number | null;
  tasks: Items;
  days: string;
  timeZone: string;
  close: () => void;
}) {
  const mayRead = useMay("tasks.get");
  const linked = useHas("tasks.get") && mayRead && canOpen("task");
  const [show, reveal] = useState(10);
  const done = focus === "prior" || focus === "recent" || focus === "median";
  const explain = {
    todo: t("Tasks that haven’t started yet."),
    working: t("Tasks in progress. Open a task to check its work."),
    waiting: t("These tasks need an earlier task to finish."),
    blocked: t("These tasks are stuck or have failed. Open one to see why and decide what to do."),
    recent: t("Tasks marked done with a finish date. This does not confirm customer acceptance."),
    prior: t("Tasks marked done with a finish date. This does not confirm customer acceptance."),
    median: t(
      "Median time from creation to finish, including time spent waiting. A dash means a time is missing.",
    ),
  };
  return (
    <Dialog
      open
      title={title + " · " + (focus === "median" ? spent(median) : count(tasks.length))}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      about={
        <>
          {done && (
            <span className="block">
              {days} · {timeZone}
            </span>
          )}
          {explain[focus]}
        </>
      }
    >
      {!tasks.length ? (
        <p className="text-fg2">{t("No matching tasks")}</p>
      ) : (
        <List>
          {tasks.slice(0, show).map((item) => {
            const at = done ? item.ended_at! : item.created_at;
            const when = date(at, { timeZone }) + " · " + clock(at, { timeZone });
            return (
              <Row
                stack
                key={item.id}
                title={<bdi className="whitespace-normal wrap-anywhere">{item.title}</bdi>}
                sub={
                  done
                    ? when +
                      " · " +
                      (item.proofs
                        ? tn(item.proofs, "1 piece of evidence", "{n} pieces of evidence")
                        : t("No evidence attached"))
                    : t("Added {date}", { date: when })
                }
                meta={done ? spent(elapsed(item)) : <StateLabel state={item.state} words={taskWords} />}
                onOpen={
                  linked
                    ? () => {
                        close();
                        openPanel("task", item.id);
                      }
                    : undefined
                }
              />
            );
          })}
        </List>
      )}
      {show < tasks.length && (
        <Button size="sm" onClick={() => reveal(show + 10)}>
          {t("Show more")}
        </Button>
      )}
    </Dialog>
  );
}
