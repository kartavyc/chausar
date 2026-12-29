import { useState } from "react";
import type { UsageRow } from "@/contracts";
import { locale, t } from "@/i18n";
import { Segmented } from "@/kit";
import { Chart } from "@/kit/chart";
import { shift } from "@/features/routines/week-days";
import { dollars, isoDay, type Window } from "./usage-dates";

export const tokens = (r: UsageRow) =>
  r.turns_without_tokens === r.turns ? null : r.tokens_in + r.tokens_out;

export function Trend({ history, range }: { history: UsageRow[]; range: Window }) {
  const [metric, set] = useState<"turns" | "tokens" | "cost">("turns");
  const byDate = new Map(history.map((r) => [r.key, r]));
  const days = Array.from({ length: range.days }, (_, i) => shift(range.first, i));
  const dates = new Intl.DateTimeFormat(locale(), { day: "numeric", month: "short", timeZone: "UTC" });
  const paid = metric === "cost";
  const title = paid
    ? t("Recorded cost by day")
    : metric === "tokens"
      ? t("Tokens by day")
      : t("AI turns by day");
  const values = days.map((day) => {
    const r = byDate.get(isoDay(day));
    if (metric === "tokens") return r ? tokens(r) : 0;
    return paid ? (r?.cost_micros ?? null) : (r?.turns ?? 0);
  });
  return (
    <section>
      <div className="flex items-center justify-between gap-2 flex-wrap mb-2">
        <h3 className="font-semibold">{title}</h3>
        <Segmented
          label={t("Daily chart")}
          value={metric}
          onChange={set}
          options={[
            { value: "turns", label: t("AI turns") },
            { value: "tokens", label: t("Tokens") },
            { value: "cost", label: t("Cost") },
          ]}
        />
      </div>
      {metric === "tokens" && history.every((r) => tokens(r) == null) ? (
        <p className="p-4 text-fg2 text-sm">{t("The provider gave no token counts for these turns.")}</p>
      ) : paid && values.every((n) => n == null) ? (
        <p className="p-4 text-fg2 text-sm">{t("The provider gave no prices for these turns.")}</p>
      ) : (
        <Chart
          label={title}
          height={160}
          kind="bar"
          labels={days.map((day) => dates.format(day))}
          format={paid ? (n) => dollars(n)! : undefined}
          tick={paid ? (n) => dollars(n)! : undefined}
          series={[{ name: title, values }]}
        />
      )}
    </section>
  );
}
