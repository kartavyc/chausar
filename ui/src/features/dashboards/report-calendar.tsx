import { useState } from "react";
import type { ReportCalendarDates, ReportCalendarRow } from "@/contracts";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, SearchField, Select } from "@/kit";
import { useCan } from "@/shell/role";
import { reportText, workspaceDay, type Topic } from "./report-starters";

const dayMs = 86400000;
const limit = 5;
const calendarPrefix = /^- (Calendar|कैलेंडर) · /u;

// Shift calendar dates, not instants. The engine resolves both boundaries in
// the workspace time zone, including 23 and 25 hour days.
export function calendarDates(today: string, topic?: Topic) {
  const shift = (days: number) => new Date(Date.parse(today) + days * dayMs).toISOString().slice(0, 10);
  return {
    from: topic === "status" ? shift(-6) : today,
    to: topic === "meeting" ? shift(6) : today,
  };
}

type Pick = ReportCalendarRow & {
  label: string;
  allDay: string;
  heading: string;
  note: string;
  replace?: string;
};

function slotText(row: ReportCalendarRow, allDay = t("All day")) {
  return row.slot + (row.all_day ? " · " + allDay : "");
}

function copyLine(item: Pick) {
  const note = reportText(item.note);
  return "- " + item.label + " · " + slotText(item, item.allDay) + (note ? " · " + note : "");
}

// An earlier report contains no hidden pointers. The owner chooses an exact,
// unique old line. A changed line can never redirect the replacement.
export function calendarLines(body: string) {
  const counts = new Map<string, number>();
  for (const line of body.split("\n")) {
    if (calendarPrefix.test(line)) counts.set(line, (counts.get(line) ?? 0) + 1);
  }
  return [...counts.keys()].filter((line) => counts.get(line) === 1);
}

export function withCalendar(body: string, selected: Pick[]) {
  if (!selected.length) return body;
  const lines = body.split("\n").map((line) => {
    const row = selected.find((item) => item.replace === line);
    return row ? copyLine(row) : line;
  });
  const added = selected.filter((row) => !row.replace).map(copyLine);
  const section = added.length ? "## " + selected[0]!.heading + "\n\n" + added.join("\n") : "";
  return [lines.join("\n"), section].filter(Boolean).join("\n\n");
}

export function useReportCalendar(source: string, onChange: () => void) {
  const { timezone } = useWorkspace();
  const can = useCan();
  const ops = ["dashboards.report_calendar", "calendar.events"] as const;
  const allowed = useHasAll(ops) && ops.every(can);
  const [dates, choose] = useState<ReportCalendarDates>();
  const [selected, select] = useState<Pick[]>([]);
  function set(items: Pick[]) {
    onChange();
    select(items);
  }
  const valid =
    !!dates && dates.from <= dates.to && Date.parse(dates.to) - Date.parse(dates.from) < 7 * dayMs;
  // Opening a new draft must not surface another editor’s cached invitation titles.
  const [session] = useState(() => String(Date.now()));
  const q = useOp("dashboards.report_calendar", dates ?? { from: "", to: "" }, {
    revision: session,
    topics: ["calendar", "workspaces", "devices", "privacy"],
    enabled: allowed && valid,
  });
  const current = allowed && valid && !q.error && q.data?.timezone === timezone ? q.data : undefined;
  const rows = current?.rows ?? [];
  const prior = dates ? calendarLines(source) : [];
  const check = dates && selected.length ? { dates, revisions: selected.map((r) => r.revision) } : undefined;
  const stale = selected.some(
    (item) =>
      !rows.some((r) => r.revision === item.revision) || (item.replace && !prior.includes(item.replace)),
  );
  const body = withCalendar(source, selected);
  const identity = (line: string) =>
    line
      .replace(calendarPrefix, "")
      .replace(/^(\d{4}-\d{2}-\d{2}(?: – \d{4}-\d{2}-\d{2})? · )पूरा दिन(?= · |$)/u, "$1All day");
  const duplicate = selected.some((row) => {
    const entry = identity(copyLine(row));
    return (
      body.split("\n").filter((line) => calendarPrefix.test(line) && identity(line) === entry).length > 1
    );
  });
  return {
    dates,
    choose,
    selected,
    set,
    allowed,
    timezone,
    valid,
    q,
    current,
    rows,
    prior,
    check,
    stale,
    duplicate,
    body,
  };
}

function Entry({ row }: { row: ReportCalendarRow }) {
  return (
    <div>
      <bdi className="block font-medium">{row.title.trim() || t("Untitled")}</bdi>
      <bdi className="nums block">{slotText(row)}</bdi>
      {row.overlaps && <p className="text-fg2">{t("Overlaps another time in this list")}</p>}
    </div>
  );
}

export function ReportCalendar({
  calendar,
  topic,
  day,
}: {
  calendar: ReturnType<typeof useReportCalendar>;
  topic?: Topic;
  day?: string;
}) {
  const { dates, choose, selected, set, allowed, timezone, valid, q, current, rows, prior } = calendar;
  const [filter, search] = useState("");
  if (!allowed && !selected.length) return null;
  if (!dates)
    return (
      <div>
        <Button size="sm" onClick={() => choose(calendarDates(day ?? workspaceDay(timezone), topic))}>
          {t("Check calendar times")}
        </Button>
      </div>
    );
  const ready = !!current && !q.isFetching;
  const term = filter.trim().toLocaleLowerCase();
  const choices = rows.filter(
    (row) =>
      !selected.some((item) => item.key === row.key) &&
      (row.title + " " + slotText(row)).toLocaleLowerCase().includes(term),
  );
  return (
    <section
      aria-label={t("Calendar times")}
      className="min-w-0 space-y-2 border-y border-line py-3 text-sm wrap-anywhere"
    >
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="font-medium">
          {t("Calendar times")} · {timezone}
        </h3>
        {allowed && valid && (
          <Button size="sm" busy={q.isFetching} onClick={() => void q.refetch()}>
            {t("Refresh calendar times")}
          </Button>
        )}
        {!selected.length && (
          <Button size="sm" kind="ghost" onClick={() => choose(undefined)}>
            {t("Hide")}
          </Button>
        )}
      </div>
      <p className="text-fg2">
        {t(
          "Check up to seven days of saved events. All-day events show their full dates. This doesn’t sync accounts or confirm attendance.",
        )}
      </p>
      <div className="flex flex-wrap gap-2">
        <Field label={t("First day")}>
          <Input
            type="date"
            disabled={!!selected.length}
            value={dates.from}
            onChange={(e) => choose({ ...dates, from: e.target.value })}
          />
        </Field>
        <Field label={t("Last day")}>
          <Input
            type="date"
            disabled={!!selected.length}
            value={dates.to}
            onChange={(e) => choose({ ...dates, to: e.target.value })}
          />
        </Field>
      </div>
      <p>
        {t(
          "Only dates, any scheduled times with their time zone and your note go into the report. Event titles stay here.",
        )}
      </p>
      {!allowed ? (
        <p role="alert">{t("Calendar access is unavailable")}</p>
      ) : !valid ? (
        <p role="alert">{t("Choose one to seven days in order.")}</p>
      ) : q.error ? (
        <ErrorNote error={q.error} />
      ) : q.isFetching ? (
        <p role="status">{t("Checking calendar")}</p>
      ) : !current ? (
        <p role="alert">{t("The workspace time zone changed. Refresh the calendar times.")}</p>
      ) : (
        current.more && (
          <p role="status">
            {t("Only the first 100 events are shown. Choose fewer days to see later times.")}
          </p>
        )
      )}
      {selected.map((item) => {
        const latest = rows.find((r) => r.key === item.key);
        const changed = item.revision !== latest?.revision;
        const update = (patch: Partial<Pick>) =>
          set(selected.map((r) => (r === item ? { ...r, ...patch } : r)));
        return (
          <div key={item.key} className="space-y-2 rounded-md bg-inner p-3">
            {ready && latest ? (
              <Entry row={changed ? item : latest} />
            ) : (
              <bdi>{slotText(item, item.allDay)}</bdi>
            )}
            {ready && changed && (
              <div role="alert" className="space-y-1 rounded-md bg-wait-soft p-2">
                {latest ? (
                  <>
                    <p>{t("This event changed. Review the new details and check your note.")}</p>
                    <Entry row={latest} />
                    <Button size="sm" onClick={() => update(latest)}>
                      {t("Use updated event")}
                    </Button>
                  </>
                ) : (
                  t("This event is no longer listed for these dates. Remove it or refresh to check again.")
                )}
              </div>
            )}
            <Field label={t("Note for readers")} optional>
              <Input maxLength={300} value={item.note} onChange={(e) => update({ note: e.target.value })} />
            </Field>
            {(!!prior.length || item.replace) && (
              <Field label={t("Add a line or replace a whole calendar line")}>
                <Select
                  value={item.replace ?? "add"}
                  onChange={(v) => update({ replace: v === "add" ? undefined : v })}
                  options={[
                    { value: "add", label: t("Add a new line") },
                    ...prior
                      .filter((line) => !selected.some((p) => p !== item && p.replace === line))
                      .map((line) => ({ value: line, label: line })),
                  ]}
                />
              </Field>
            )}
            {item.replace && (
              <p>
                {t("Line to replace")} · <bdi>{item.replace}</bdi>
              </p>
            )}
            <Button size="sm" onClick={() => set(selected.filter((r) => r !== item))}>
              {t("Remove from report")}
            </Button>
          </div>
        );
      })}
      {calendar.duplicate && (
        <p role="alert">{t("This line appears twice. Add a different note or replace the saved line.")}</p>
      )}
      {!!selected.length && <p className="text-fg2">{t("Remove the selected times to change dates.")}</p>}
      {ready &&
        (selected.length >= limit ? (
          <p role="status">{t("Five events included. Remove one to choose another.")}</p>
        ) : (
          <>
            <SearchField value={filter} onChange={search} placeholder={t("Find an event or time")} />
            {!choices.length && <p role="status">{t("No more matching times for these dates.")}</p>}
            <div className="max-h-60 divide-y divide-line overflow-y-auto">
              {choices.map((row) => (
                <div key={row.key} className="space-y-1 py-2">
                  <Entry row={row} />
                  <Button
                    size="sm"
                    onClick={() =>
                      set([
                        ...selected,
                        {
                          ...row,
                          label: t("Calendar"),
                          allDay: t("All day"),
                          heading: t("Scheduled times"),
                          note: "",
                        },
                      ])
                    }
                  >
                    {row.all_day ? t("Include dates") : t("Include time")}
                  </Button>
                </div>
              ))}
            </div>
          </>
        ))}
    </section>
  );
}

export function CalendarNotice({
  calendar,
  inbox,
  busy,
  convert,
}: {
  calendar: ReturnType<typeof useReportCalendar>;
  inbox: { selected: unknown[]; stale: boolean };
  busy: boolean;
  convert: () => void;
}) {
  if (!calendar.check)
    return inbox.selected.length ? (
      <p className="text-sm text-fg2">
        {t("Editing the source keeps these lines as text and stops Inbox checks.")}
      </p>
    ) : null;
  return (
    <div className="space-y-2 text-sm">
      <p>{t("Change times and notes above. Editing the full text stops calendar and Inbox checks.")}</p>
      <Button
        size="sm"
        disabled={busy || calendar.stale || inbox.stale || calendar.duplicate}
        onClick={convert}
      >
        {t("Keep as text and stop checks")}
      </Button>
    </div>
  );
}
