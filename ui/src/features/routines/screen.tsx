import { downloadSchedule } from "./calendar";
import { CalendarPlus, Repeat } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import type { RoutineRow, WeekEntry } from "@/contracts";
import { useOp } from "@/engine";
import { useNames } from "@/features/workflows/names";
import { t, tn } from "@/i18n";
import {
  Button,
  Empty,
  List,
  Load,
  Page,
  Row,
  Section,
  Segmented,
  StateLabel,
  Status,
  Time,
  useNow,
  full,
  clock,
  date,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { go, useQueryValue } from "@/shell/router";
import { Week } from "./week";
import { WebRoutines } from "./webhooks";
import { EditRoutine } from "./edit";
import { TOPICS, doing, outcomes, states, waits, whenOf } from "./words";

/** Everything that happens again and again, and when it comes next. */
export default function RoutinesScreen() {
  const [show, setShow] = useQueryValue("show");
  const [fresh, setFresh] = useQueryValue("new");
  const [open, setOpen] = useQueryValue("open");
  useEffect(() => {
    if (!open) return;
    openPanel("routine", open);
    setOpen(null);
  }, [open, setOpen]);
  const q = useOp("routines.list", {}, { topics: TOPICS, enabled: show !== "week" });
  const add = (
    <Button kind="primary" onClick={() => setFresh("1")}>
      {t("New routine")}
    </Button>
  );
  return (
    <Page
      title={t("Routines")}
      width={show === "week" ? "wide" : "reading"}
      actions={show === "apps" ? undefined : add}
      tools={
        q.data || show === "week" ? (
          <Segmented
            label={t("Show")}
            value={show === "week" || show === "next" || show === "apps" ? show : "all"}
            onChange={(v) => {
              setShow(v === "all" ? null : v);
            }}
            options={[
              { value: "all", label: t("All") },
              { value: "week", label: t("Week") },
              { value: "next", label: t("Next 7 days") },
              { value: "apps", label: t("From apps") },
            ]}
          />
        ) : undefined
      }
    >
      {show === "apps" ? (
        <WebRoutines />
      ) : show === "week" ? (
        <Week />
      ) : (
        <Load
          query={q}
          isEmpty={(l) => show !== "next" && l.length === 0}
          empty={
            <Empty icon={Repeat} title={t("No routines yet")} action={add}>
              {t("For example, a summary every morning, or a look every hour for new orders.")}
            </Empty>
          }
        >
          {(list) => (show === "next" ? <Next /> : <All list={list} />)}
        </Load>
      )}
      {fresh && (
        <EditRoutine
          onClose={() => setFresh(null)}
          onSaved={(id) => {
            setFresh(null);
            openPanel("routine", id);
          }}
        />
      )}
    </Page>
  );
}

function All({ list }: { list: RoutineRow[] }) {
  const names = useNames();
  const order = { failing: 0, active: 1, paused: 2, finished: 3, removed: 4 };
  const sorted = list.toSorted(
    (a, b) => order[a.state] - order[b.state] || (a.next_at ?? Infinity) - (b.next_at ?? Infinity),
  );
  return (
    <List aria-label={t("Routines")}>
      {sorted.map((r) => (
        <Row
          key={r.id}
          title={r.title}
          sub={
            waits(r) ??
            [
              whenOf(r),
              r.ends_at != null &&
                (r.state === "finished" && r.last
                  ? t(outcomes[r.last.outcome][1])
                  : t("Deadline · {time}", { time: full(r.ends_at) })),
              doing(r.do, names),
            ]
              .filter(Boolean)
              .join(" · ")
          }
          stack
          onOpen={() => openPanel("routine", r.id)}
          meta={
            <>
              {waits(r) ? (
                <Status tone="needs">{t("Needs you")}</Status>
              ) : r.run_id ? (
                <Status tone="working">{t("Working on it")}</Status>
              ) : (
                r.next_at && (
                  <span>
                    {t("Next")} <Time at={r.next_at} />
                  </span>
                )
              )}
              <span className="flex w-24 narrow:w-auto">
                <StateLabel state={r.state} words={states} />
              </span>
            </>
          }
        />
      ))}
    </List>
  );
}

const DAY = 86_400_000;
/** The next seven days as a list, day by day, workflows on a schedule included. */
function Next() {
  const now = useNow();
  const [from] = useState(() => Date.now());
  const q = useOp("routines.week", { from, days: 7 }, { topics: [...TOPICS, "workflows"], every: 60_000 });
  const days = useMemo(() => {
    const by = new Map<string, WeekEntry[]>();
    for (const e of q.data?.entries ?? []) {
      const day = date(e.at, { weekday: true, timeZone: q.data?.timezone });
      by.set(day, [...(by.get(day) ?? []), e]);
    }
    return [...by];
  }, [q.data]);
  return (
    <Load
      query={q}
      isEmpty={(w) => !w.entries.length && !w.frequent.length}
      empty={<Empty title={t("Nothing in the next 7 days")} />}
    >
      {(w) => (
        <>
          {w.entries.some((e) => !e.outcome && e.at >= now) && (
            <div className="mb-6 flex flex-wrap items-center gap-3">
              <Button icon={CalendarPlus} onClick={() => downloadSchedule(w.entries, Date.now())}>
                {t("Download calendar")}
              </Button>
              <span className="max-w-sm text-sm text-mute">
                {t("A copy of upcoming times only. Frequently repeated runs and later changes are excluded.")}
              </span>
            </div>
          )}
          {w.frequent.length > 0 && (
            <Section title={t("All the time")}>
              <List aria-label={t("All the time")}>
                {w.frequent.map((f) => (
                  <Row
                    key={JSON.stringify([f.routine_id, f.workflow_id, f.trigger_id, f.when, f.title])}
                    title={f.title}
                    sub={f.when}
                    meta={
                      <span>{tn(Math.round(f.times / 7), "about once a day", "about {n} times a day")}</span>
                    }
                    {...open(f)}
                  />
                ))}
              </List>
            </Section>
          )}
          {days.map(([day, list]) => (
            <Section key={day} title={day}>
              <List aria-label={day}>
                {list.map((e, i) => (
                  <Row
                    key={JSON.stringify([e.routine_id, e.workflow_id, e.trigger_id, e.at, e.run_id, i])}
                    lead={
                      <span className="nums w-20 text-mute">{clock(e.at, { timeZone: w.timezone })}</span>
                    }
                    title={e.title}
                    meta={
                      e.outcome && <Status tone={outcomes[e.outcome][0]}>{t(outcomes[e.outcome][1])}</Status>
                    }
                    {...open(e)}
                  />
                ))}
              </List>
            </Section>
          ))}
          <p className="mt-4 text-sm text-mute">
            {t("Times in {zone}, until {date}", {
              zone: w.timezone,
              date: full(from + 7 * DAY, { timeZone: w.timezone }),
            })}
          </p>
        </>
      )}
    </Load>
  );
}
const open = (e: { routine_id?: string | null; workflow_id?: string | null }) => ({
  onOpen: () => (e.routine_id ? openPanel("routine", e.routine_id) : go(`/workflows/${e.workflow_id}`)),
});
