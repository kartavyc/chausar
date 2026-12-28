import { useMemo, useState } from "react";
import type { Span } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { dayReader } from "@/features/routines/week-days";
import { dayLabel, periodOf } from "@/features/settings/usage-dates";
import { t } from "@/i18n";
import { Button, Waiting, count, useNow } from "@/kit";

export function DailyUsage() {
  const [open, show] = useState(false);
  return (
    <div className="mt-4 border-t border-line pt-4">
      <Button aria-expanded={open} onClick={() => show(!open)}>
        {t("Daily AI usage")}
      </Button>
      {open && <RecentUsage />}
    </div>
  );
}

function RecentUsage() {
  const { id, timezone } = useWorkspace();
  const now = useNow();
  const readDay = useMemo(() => dayReader(timezone), [timezone]);
  const today = readDay(now);
  const range = useMemo(() => periodOf("week", today, timezone, "", ""), [today, timezone]);
  const span: Span = { from: range?.from ?? 0, to: range?.to ?? 0, by: "day", workspace_id: id };
  const usage = useOp("usage.summary", span, { enabled: !!range, topics: ["usage"] });
  if (!range)
    return (
      <p role="alert" className="mt-2 text-sm">
        {t("Daily AI usage is unavailable.")}
      </p>
    );
  const days = (usage.data ?? []).flatMap((row) => {
    const date = Date.parse(row.key + "T00:00Z");
    return date >= range.first && date <= range.last ? [{ row, date }] : [];
  });
  return (
    <div className="mt-2 space-y-2 text-sm">
      <p className="text-fg2">
        {t("Last 7 days in this workspace")} · {range.range} · {timezone}
      </p>
      {usage.isError ? (
        <div className="flex flex-wrap items-center gap-2">
          <p role="alert">{t("Daily AI usage is unavailable.")}</p>
          <Button size="sm" busy={usage.isFetching} onClick={() => void usage.refetch()}>
            {t("Try again")}
          </Button>
        </div>
      ) : usage.isPending ? (
        <Waiting rows={2} />
      ) : !days.length ? (
        <p>{t("No AI usage recorded in this period.")}</p>
      ) : (
        <table aria-label={t("Daily AI usage")} className="w-full table-auto text-left">
          <thead className="text-fg2">
            <tr>
              <th scope="col" className="py-1 pr-2">
                {t("Day")}
              </th>
              <th scope="col" className="py-1 pr-2 text-right">
                {t("Turns")}
              </th>
              <th scope="col" className="py-1 text-right">
                {t("Reported tokens")}
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-line">
            {days.map(({ row, date }) => (
              <tr key={row.key}>
                <th scope="row" className="py-1 pr-2 font-normal">
                  {dayLabel(date)}
                  {date === today && " · " + t("In progress")}
                </th>
                <td className="nums py-1 pr-2 text-right">{count(row.turns)}</td>
                <td className="nums py-1 text-right">
                  {row.turns_without_tokens < row.turns
                    ? count(row.tokens_in + row.tokens_out)
                    : t("Unavailable")}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
