import { CalendarPlus, ChevronLeft, ChevronRight, Plus } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import type { WeekEntry, WeekFrequent, WorkflowSchedule } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { locale, t, tn } from "@/i18n";
import { Button, IconButton, List, Load, Row, Section, Status, clock, cx, date, full, useNow } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { downloadSchedule } from "./calendar";
import { CalendarFeed } from "./calendar-feed";
import { EditRoutine } from "./edit";
import { ScheduleTimezone, useScheduleClock } from "./timezone";
import { dayReader, proposedTime, shift, weekOf } from "./week-days";
import { TOPICS, outcomes } from "./words";

const label = (day: number) => date(day, { weekday: true, timeZone: "UTC" });
const open = (item: WeekEntry | WeekFrequent) =>
  item.routine_id ? openPanel("routine", item.routine_id) : go(`/workflows/${item.workflow_id}`);
const failed = (e: WeekEntry) => e.outcome === "failed";
const count = (n: number) => tn(n, "1 event", "{n} events");

export function Week() {
  const workspace = useWorkspace();
  const owner = useOwner();
  const { local, change, scope } = useScheduleClock(owner);
  const [device, setDevice] = useState(false);
  const zone = device ? local : workspace.timezone;
  const read = useMemo(() => dayReader(zone), [zone]);
  const now = useNow();
  const today = read(now);
  const [selection, select] = useState<number>();
  const day = selection ?? today;
  const { days, from } = weekOf(day);
  const q = useOp(
    "routines.week",
    { from, days: 7, calendar_timezone: zone, device_timezone_change: change },
    { enabled: owner !== undefined, topics: [...TOPICS, "workflows", "workspaces"], every: 60_000 },
  );
  const [start, setStart] = useState<WorkflowSchedule>();
  const slots = useMemo(() => {
    const map = new Map<number, WeekEntry[]>();
    for (const entry of q.data?.entries ?? []) {
      const key = read(entry.at);
      const list = map.get(key) ?? [];
      list.push(entry);
      map.set(key, list);
    }
    return map;
  }, [q.data, read]);
  const entries = slots.get(day) ?? [];
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  const weekdays = new Intl.DateTimeFormat(locale(), { timeZone: "UTC", weekday: "short" });
  const when = proposedTime(day, now, zone);
  return (
    <div className="@container">
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <h2 aria-live="polite" className="text-lg font-medium">
          {date(shift(from, -3), { timeZone: "UTC" })} –{" "}
          {date(shift(from, 3), { timeZone: "UTC", year: true })}
        </h2>
        <div className="flex items-center gap-1">
          <IconButton icon={ChevronLeft} label={t("Previous week")} onClick={() => select(shift(day, -7))} />
          <Button size="sm" onClick={() => select(undefined)}>
            {t("Today")}
          </Button>
          <IconButton icon={ChevronRight} label={t("Next week")} onClick={() => select(shift(day, 7))} />
        </div>
      </div>
      <div className="mb-4 flex flex-wrap items-center gap-x-2 text-sm text-fg2">
        <span>{device ? t("Device time · {zone}", { zone }) : t("Workspace time · {zone}", { zone })}</span>
        {local &&
          local !==
            Intl.DateTimeFormat("en", { timeZone: workspace.timezone }).resolvedOptions().timeZone && (
            <Button size="sm" kind="ghost" className="text-accent-text" onClick={() => setDevice(!device)}>
              {device ? t("Show workspace time") : t("Show my time")}
            </Button>
          )}
      </div>
      {change && q.data?.timezone_review && (
        <ScheduleTimezone
          key={scope + change.to}
          scope={scope}
          change={change}
          review={q.data.timezone_review}
          refresh={() => void q.refetch()}
        />
      )}
      <div role="group" aria-label={t("Choose a day")} className="grid grid-cols-7 gap-1 @min-[46rem]:gap-2">
        {days.map((d, i) => {
          const list = slots.get(d) ?? [];
          const errors = list.filter(failed).length;
          const active = day === d;
          const summary = [
            label(d),
            q.data && count(list.length),
            errors > 0 && t("{n} failed", { n: errors }),
          ]
            .filter(Boolean)
            .join(", ");
          return (
            <button
              key={i}
              type="button"
              ref={(el) => {
                buttons.current[i] = el;
              }}
              aria-label={summary}
              aria-pressed={active}
              aria-current={d === today ? "date" : undefined}
              tabIndex={active ? 0 : -1}
              onClick={() => select(d)}
              onKeyDown={(e) => {
                const step = (
                  { ArrowLeft: -1, ArrowRight: 1, Home: -i, End: 6 - i, PageUp: -7, PageDown: 7 } as Record<
                    string,
                    number
                  >
                )[e.key];
                if (step === undefined || e.altKey || e.metaKey || e.ctrlKey) return;
                e.preventDefault();
                select(shift(d, step));
                buttons.current[(i + step + 7) % 7]?.focus();
              }}
              className={cx(
                "flex min-w-0 flex-col items-center rounded-lg border px-0.5 py-2 focus-visible:outline-2 focus-visible:outline-focus @min-[46rem]:items-stretch @min-[46rem]:px-2.5 @min-[46rem]:text-left",
                active
                  ? "border-accent-line bg-accent-soft ring-1 ring-accent-line"
                  : "border-line bg-surface hover:bg-hover",
              )}
            >
              <span className="flex flex-col items-center gap-1 @min-[46rem]:flex-row @min-[46rem]:justify-between">
                <span className="max-w-full truncate text-xs font-medium text-fg2">{weekdays.format(d)}</span>
                <span
                  className={cx(
                    "nums flex size-7 items-center justify-center rounded-full font-semibold",
                    d === today && "bg-accent text-accent-ink",
                  )}
                >
                  {new Date(d).getUTCDate()}
                </span>
              </span>
              <span className={cx("nums mt-1 text-xs", errors ? "font-semibold text-fail" : "text-fg2")}>
                {!q.data ? (
                  "…"
                ) : (
                  <>
                    <span className="@min-[46rem]:hidden">
                      {list.length || "–"}
                      {errors ? " ×" : ""}
                    </span>
                    <span className="hidden @min-[46rem]:inline">
                      {errors ? t("{n} failed", { n: errors }) : count(list.length)}
                    </span>
                  </>
                )}
              </span>
              <span className="mt-2 hidden space-y-2 border-t border-line pt-2 @min-[46rem]:block">
                {list.slice(0, 2).map((e, j) => (
                  <span key={j} className="block truncate text-sm" title={e.title}>
                    <span className={cx("nums block text-xs", failed(e) ? "text-fail" : "text-fg2")}>
                      {clock(e.at, { timeZone: zone })}
                    </span>
                    {e.title}
                  </span>
                ))}
                {list.length > 2 && (
                  <span className="block text-xs text-fg2">{t("+{n} more", { n: list.length - 2 })}</span>
                )}
              </span>
            </button>
          );
        })}
      </div>
      <Load query={q}>
        {(w) => (
          <>
            <div className="mt-6 mb-2 flex flex-wrap items-center justify-between gap-2">
              <h3 className="font-medium" aria-live="polite">
                {label(day)}
              </h3>
              {owner && when && (
                <Button size="sm" icon={Plus} onClick={() => setStart({ at: when, timezone: zone })}>
                  {t("Add on this day")}
                </Button>
              )}
            </div>
            {entries.length ? (
              <List aria-label={label(day)}>
                {entries.map((item, i) => {
                  const outcome = item.outcome && outcomes[item.outcome];
                  return (
                    <Row
                      key={JSON.stringify([item.run_id, item.trigger_id, item.routine_id, item.at, i])}
                      stack
                      lead={
                        <time
                          className="nums w-20 text-sm text-fg2"
                          title={full(item.at, { timeZone: zone })}
                          dateTime={new Date(item.at).toISOString()}
                        >
                          {clock(item.at, { timeZone: zone })}
                        </time>
                      }
                      title={item.title}
                      sub={item.workflow_id ? t("Workflow") : t("Routine")}
                      onOpen={() => open(item)}
                      meta={
                        outcome ? (
                          <Status tone={outcome[0]}>{t(outcome[1])}</Status>
                        ) : item.at <= now ? (
                          t("Awaiting update")
                        ) : (
                          t("Scheduled")
                        )
                      }
                      showActions
                      actions={
                        item.run_id && (
                          <Button size="sm" kind="ghost" onClick={() => go(`/workflows/runs/${item.run_id}`)}>
                            {t("View run")}
                          </Button>
                        )
                      }
                    />
                  );
                })}
              </List>
            ) : (
              <p className="py-4 text-sm text-fg2">{t("No individual events on this day.")}</p>
            )}
            {w.frequent.length > 0 && (
              <Section title={t("Frequent runs this week")}>
                <List>
                  {w.frequent.map((f) => (
                    <Row
                      key={f.routine_id ?? f.trigger_id ?? f.workflow_id}
                      stack
                      title={f.title}
                      sub={f.when}
                      meta={f.times >= 10000 ? t("10,000+ events") : count(f.times)}
                      onOpen={() => open(f)}
                    />
                  ))}
                </List>
              </Section>
            )}
            {w.entries.some((e) => !e.outcome && e.at > now) && (
              <div className="mt-6 flex flex-wrap items-center gap-3 border-t border-line pt-4">
                <Button size="sm" icon={CalendarPlus} onClick={() => downloadSchedule(w.entries, Date.now())}>
                  {t("Download calendar")}
                </Button>
                <span className="max-w-sm text-sm text-fg2">
                  {t(
                    "A copy of upcoming times only. Frequently repeated runs and later changes are excluded.",
                  )}
                </span>
              </div>
            )}
            {owner && <CalendarFeed />}
          </>
        )}
      </Load>
      {start && (
        <EditRoutine
          start={start}
          onClose={() => setStart(undefined)}
          onSaved={(id) => {
            setStart(undefined);
            openPanel("routine", id);
          }}
        />
      )}
    </div>
  );
}
