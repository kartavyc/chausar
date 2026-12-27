import { ArrowLeft, Quote, RotateCcw } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { t, tn } from "@/i18n";
import { Button } from "../button";
import { cx } from "../cx";
import { Checkbox, Select } from "../field";
import {
  compareRows,
  comparisonQuote,
  pointsLabel,
  preferenceLabel,
  type DataRow,
  type Priorities,
  type Priority,
} from "./comparison";

type Props = {
  title: string;
  headers: string[];
  rows: DataRow[];
  onBack: () => void;
  quote?: (words: string) => void;
};

export function Compare({ title, headers, rows, onBack, quote }: Props) {
  const [priorities, set] = useState<Priorities>({});
  const [differences, only] = useState(false);
  const back = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => back.current?.focus(), []);
  const comparison = compareRows(headers, rows, priorities);
  const { names, named, scores, total, result } = comparison;
  const fields = comparison.fields.slice(named ? 1 : 0);
  const changed = fields.filter((f) => f.different).length;
  const unscored = fields
    .filter((f) => !f.priority)
    .map((f) => f.label)
    .join(", ");
  const words = quote && comparisonQuote(title, comparison, differences);
  return (
    <section aria-label={t("Comparison")} className="@container min-w-0 space-y-3 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" kind="ghost" icon={ArrowLeft} ref={back} onClick={onBack}>
          {t("Back to data")}
        </Button>
        <span className="ml-auto text-fg2">{tn(changed, "1 difference", "{n} differences")}</span>
        {changed > 0 && changed < fields.length && (
          <Checkbox checked={differences} onChange={only} label={t("Differences only")} />
        )}
      </div>
      {fields.some((f) => f.numeric) && (
        <p className="text-fg2">
          {t("Choose lower or higher for each priority. Tied best values each earn full points.")}
        </p>
      )}
      <div
        tabIndex={0}
        role="region"
        aria-label={t("Compared values")}
        className="max-h-[52vh] overflow-auto rounded-lg border border-line"
      >
        <table
          aria-label={t("Comparison")}
          className="w-full table-fixed border-separate border-spacing-0 text-left wrap-anywhere"
          style={{ minWidth: `calc(clamp(6.5rem, 38cqw, 10.75rem) + ${names.length * 5.25}rem)` }}
        >
          <thead className="sticky top-0 z-10 bg-wash">
            <tr>
              <th
                scope="col"
                className="sticky left-0 w-[clamp(6.5rem,38cqw,10.75rem)] border-r border-line bg-wash px-2 py-2 @md:px-3 font-medium text-fg2"
              >
                {named ? comparison.fields[0]!.label : t("Source row")}
              </th>
              {names.map((n, j) => (
                <th
                  key={j}
                  scope="col"
                  className="border-r border-line px-2 py-2 @md:px-3 font-semibold last:border-0"
                >
                  {named && <div className="font-normal text-mute">{n.source}</div>}
                  {n.label}
                  {total > 0 && (
                    <div className="nums font-medium">
                      {scores[j]} / {total} <span className="sr-only">{t("Points")}</span>
                      <div aria-hidden className="mt-1 h-1 overflow-hidden rounded-full bg-line">
                        <div
                          className="h-full rounded-full bg-accent"
                          style={{ width: `${(scores[j]! / total) * 100}%` }}
                        />
                      </div>
                    </div>
                  )}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {fields
              .filter((f) => !differences || f.different)
              .map(({ i, label, values, numeric, reason, priority, awards }) => (
                <tr key={i}>
                  <th
                    scope="row"
                    className="sticky left-0 border-t border-r border-line bg-surface px-2 py-2 text-left font-medium"
                  >
                    <span className="pl-1">{label}</span>
                    {numeric && (
                      <div className="mt-1 flex flex-wrap gap-0.5">
                        <Select<Priority["prefer"] | "none">
                          quiet
                          className="bg-wash px-1!"
                          label={t("Preference for {name}", { name: label })}
                          value={priority?.prefer ?? "none"}
                          options={[
                            { value: "none", label: t("No score") },
                            { value: "lower", label: preferenceLabel("lower") },
                            { value: "higher", label: preferenceLabel("higher") },
                          ]}
                          onChange={(prefer) =>
                            set({
                              ...priorities,
                              [i]: prefer === "none" ? undefined : { prefer, points: priority?.points ?? 1 },
                            })
                          }
                        />
                        {priority && (
                          <Select
                            quiet
                            className="bg-wash px-1!"
                            label={t("Points for {name}", { name: label })}
                            value={String(priority.points)}
                            options={[1, 2, 3, 4, 5].map((n) => ({
                              value: String(n),
                              label: pointsLabel(n),
                            }))}
                            onChange={(n) => set({ ...priorities, [i]: { ...priority, points: Number(n) } })}
                          />
                        )}
                      </div>
                    )}
                    {reason && <div className="pl-1 font-normal text-mute">{reason}</div>}
                  </th>
                  {values.map((value, j) => (
                    <td
                      key={j}
                      className={cx(
                        "nums border-t border-r border-line px-2 py-2 @md:px-3 align-middle last:border-r-0",
                        !!awards[j] && "bg-accent-soft",
                      )}
                    >
                      {value}
                      {awards[j] ? (
                        <div className="text-sm font-medium text-accent-text">{pointsLabel(awards[j]!)}</div>
                      ) : null}
                    </td>
                  ))}
                </tr>
              ))}
          </tbody>
        </table>
      </div>
      {total > 0 && unscored && (
        <p className="text-mute wrap-anywhere">{t("Not scored · {names}", { names: unscored })}</p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <div role="status" className="font-medium text-accent-text wrap-anywhere">
          {result}
        </div>
        {total > 0 && (
          <Button size="sm" kind="ghost" icon={RotateCcw} onClick={() => set({})}>
            {t("Reset priorities")}
          </Button>
        )}
        {quote && words && (
          <Button
            className="ml-auto"
            size="sm"
            icon={Quote}
            why={words.length > 4000 && t("Select up to 4,000 characters")}
            onClick={() => quote(words)}
          >
            {t("Quote comparison in draft")}
          </Button>
        )}
      </div>
    </section>
  );
}
