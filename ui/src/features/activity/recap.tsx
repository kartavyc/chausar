import { useState } from "react";
import { type Input as OpInput, type Output, useOp, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { locale, t } from "@/i18n";
import { Button, Empty, ErrorNote, Field, Input, Section, Waiting, cx, useNow } from "@/kit";

type Period = OpInput<"conversations.recap">;
type Recap = Output<"conversations.recap">;

const earliest = "1970-01-01";
const maxDays = 366;
const presets = [7, 30, 90, maxDays];
const topics = ["messages", "runs", "agents", "workspaces", "devices"];

/** These are calendar labels. Advance them in UTC so a short or long local day still takes one slot. */
export function recapDay(start: string, offset: number): string {
  const date = new Date(`${start}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + offset);
  return date.toISOString().slice(0, 10);
}

export function validRecapEnd(through: string, first: string, today: string): boolean {
  if (!through) return true;
  const day = new Date(`${through}T00:00:00Z`);
  return (
    /^\d{4}-\d{2}-\d{2}$/.test(through) &&
    through >= first &&
    through <= today &&
    Number.isFinite(+day) &&
    day.toISOString().startsWith(through)
  );
}

export function PersonalRecap() {
  const { timezone } = useWorkspace();
  const [length, setLength] = useState("30");
  const [through, setThrough] = useState("");
  const now = useNow();
  const days = Number(length);
  const daysValid = Number.isInteger(days) && days >= 1 && days <= maxDays;
  const first = recapDay(earliest, daysValid ? days - 1 : 0);
  const parts = new Intl.DateTimeFormat("en-CA", {
    timeZone: timezone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).formatToParts(now);
  const today = ["year", "month", "day"]
    .map((part) => parts.find(({ type }) => type === part)?.value)
    .join("-");
  const throughValid = validRecapEnd(through, first, today);
  const format = new Intl.DateTimeFormat(locale(), { dateStyle: "medium", timeZone: "UTC" });
  const dayLabel = (date: string) => format.format(Date.parse(date));

  return (
    <>
      <fieldset aria-label={t("Recap period")} className="mb-5 rounded-lg border border-line p-3">
        <div className="flex flex-wrap items-start gap-4">
          <Field
            label={t("Days to include")}
            error={!daysValid && t("Enter 1 to 366 days.")}
            className="w-36"
          >
            <Input
              type="number"
              min={1}
              max={maxDays}
              value={length}
              onChange={(e) => setLength(e.currentTarget.value)}
            />
          </Field>
          <Field
            label={t("Through date")}
            hint={t("Leave blank to include today.")}
            error={
              !throughValid &&
              t("Choose a date from {first} through {today}.", {
                first: dayLabel(first),
                today: dayLabel(today),
              })
            }
          >
            <Input
              type="date"
              min={first}
              max={today}
              value={through}
              onChange={(e) => setThrough(e.currentTarget.value)}
            />
          </Field>
        </div>
        <div role="group" aria-label={t("Recap presets")} className="mt-3 flex flex-wrap gap-2">
          {presets.map((n) => (
            <Button
              key={n}
              size="sm"
              aria-pressed={days === n}
              className="aria-pressed:border-line-strong aria-pressed:bg-press"
              onClick={() => setLength(String(n))}
            >
              {t("{n} days", { n })}
            </Button>
          ))}
          <Button
            size="sm"
            aria-pressed={!through}
            className="aria-pressed:border-line-strong aria-pressed:bg-press"
            onClick={() => setThrough("")}
          >
            {t("Today")}
          </Button>
        </div>
      </fieldset>
      {daysValid && throughValid && <RecapResults period={through ? { days, through } : { days }} />}
    </>
  );
}

function RecapResults({ period }: { period: Period }) {
  const query = useOp("conversations.recap", period, { topics });
  if (query.error && !query.isFetching) {
    return (
      <ErrorNote error={{ message: t("Could not load your recap.") }} onRetry={() => void query.refetch()} />
    );
  }
  if (!query.data || query.error) return <Waiting rows={3} />;
  return <RecapReport recap={query.data} />;
}

function outcomes(row: Recap | Recap["agents"][number]): [string, number][] {
  return [
    [t("Agent runs"), row.runs],
    [t("Runs completed"), row.done],
    [t("Runs failed"), row.failed],
    [t("Runs stopped"), row.stopped],
    [t("Open runs"), row.open],
    [t("Agent replies"), row.replies],
  ];
}

function RecapReport({ recap }: { recap: Recap }) {
  const dates = new Intl.DateTimeFormat(locale(), { dateStyle: "medium", timeZone: "UTC" });
  const numbers = new Intl.NumberFormat(locale());
  const range = dates.formatRange(Date.parse(recap.start), Date.parse(recap.through));
  return (
    <>
      <p role="status" className="mb-4 break-words text-sm text-fg2">
        {t("{range} · {timezone}", { range, timezone: recap.timezone })}
      </p>
      {recap.messages || recap.runs || recap.replies ? (
        <>
          <Section title={t("Your totals")}>
            <Counts
              numbers={numbers}
              items={[
                [t("Messages you sent"), recap.messages],
                [t("Days with messages"), recap.active_days],
                [t("Active agents"), recap.active_agents],
                ...outcomes(recap),
              ]}
            />
            {recap.runs > 0 && (
              <p className="mt-2 text-sm text-fg2">
                {t(
                  "Open runs include waiting and blocked work. Stopped runs include work that reached its budget.",
                )}
              </p>
            )}
          </Section>
          <DailyMessages recap={recap} dates={dates} numbers={numbers} />
          <Section title={t("Activity by agent")}>
            {recap.active_agents > recap.agents.length && (
              <p className="mb-3 text-sm text-fg2">
                {t("Showing {shown} of {total} agents, ordered by runs.", {
                  shown: numbers.format(recap.agents.length),
                  total: numbers.format(recap.active_agents),
                })}
              </p>
            )}
            {recap.agents.length === 0 ? (
              <p className="text-sm text-fg2">{t("No agent runs in this period.")}</p>
            ) : (
              <ul className="grid gap-2">
                {recap.agents.map((agent) => (
                  <li key={agent.agent_id} className="rounded-lg border border-line p-3">
                    <h3 className="mb-2 break-words font-medium">{agentName(agent)}</h3>
                    <Counts numbers={numbers} items={outcomes(agent)} />
                  </li>
                ))}
              </ul>
            )}
          </Section>
        </>
      ) : (
        <div role="status">
          <Empty title={t("No personal activity in this period.")}>
            {t("Choose another date or number of days.")}
          </Empty>
        </div>
      )}
    </>
  );
}

function Counts({ items, numbers }: { items: [string, number][]; numbers: Intl.NumberFormat }) {
  return (
    <dl className="grid grid-cols-2 gap-x-3 gap-y-2 sm:grid-cols-3">
      {items.map(([label, value]) => (
        <div key={label}>
          <dt className="text-sm text-fg2">{label}</dt>
          <dd className="font-medium tabular-nums">{numbers.format(value)}</dd>
        </div>
      ))}
    </dl>
  );
}

function DailyMessages({
  recap,
  dates,
  numbers,
}: {
  recap: Recap;
  dates: Intl.DateTimeFormat;
  numbers: Intl.NumberFormat;
}) {
  const peak = Math.max(1, ...recap.daily);
  const days = recap.daily.map((n, offset) => {
    const date = recapDay(recap.start, offset);
    return {
      date,
      label: dates.format(Date.parse(date)),
      count: numbers.format(n),
      height: (100 * n) / peak,
    };
  });
  return (
    <Section title={t("Messages by day")}>
      <div
        aria-hidden="true"
        className={cx("flex h-24 items-end border-b border-line-strong", days.length <= 31 && "gap-px")}
      >
        {days.map(({ date, label, count, height }) => (
          <div
            key={date}
            title={`${label} · ${count}`}
            className="flex h-full min-w-0 flex-1 items-end justify-center"
          >
            <div
              className="w-full max-w-12 bg-accent"
              style={{ height: `${height}%`, minHeight: height ? 1 : 0 }}
            />
          </div>
        ))}
      </div>
      <div aria-hidden="true" className="mt-1 flex justify-between gap-2 text-sm text-fg2">
        <span>{days[0]?.label}</span>
        {days.length > 1 && <span>{days.at(-1)?.label}</span>}
      </div>
      <details className="mt-2">
        <summary className="w-fit cursor-pointer font-medium">{t("Show daily counts")}</summary>
        <table className="mt-2 w-full table-fixed text-sm" aria-label={t("Daily message counts")}>
          <thead>
            <tr className="border-b border-line text-left text-fg2">
              <th scope="col" className="py-1">
                {t("Date")}
              </th>
              <th scope="col" className="py-1 text-right">
                {t("Messages")}
              </th>
            </tr>
          </thead>
          <tbody>
            {days.map(({ date, label, count }) => (
              <tr key={date} className="border-b border-line">
                <th scope="row" className="py-1 text-left font-normal">
                  <time dateTime={date}>{label}</time>
                </th>
                <td className="py-1 text-right tabular-nums">{count}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </Section>
  );
}
