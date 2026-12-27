/** What is expected to come in over the next months, and what that rests on. */
import { useState } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Chart, Load, Section, Segmented, Table, money } from "@/kit";
import { FigureLink } from "./figures";

const monthName = (ym: string) =>
  new Date(`${ym}-01T00:00:00`).toLocaleDateString(undefined, { month: "short", year: "numeric" });

export function Expected() {
  const [months, setMonths] = useState<"3" | "6" | "12">("3");
  const f = useOp("money.forecast", { months: Number(months) }, { keep: true, topics: ["money", "objects"] });
  const plans = useOp("money.recurring_revenue", {}, { topics: ["money", "objects"] });
  return (
    <>
      <Section title={t("Expected to come in")}>
        <div className="mb-3">
          <Segmented
            label={t("How far ahead")}
            value={months}
            onChange={setMonths}
            options={[
              { value: "3", label: t("3 months") },
              { value: "6", label: t("6 months") },
              { value: "12", label: t("A year") },
            ]}
          />
        </div>
        <p className="mb-3 text-fg2">
          {t(
            "A projection, not a promise. It adds up your repeating bills, what customers still owe, and what usually gets billed.",
          )}
        </p>
        <Load query={f}>
          {(x) => {
            const cur = [...new Set(x.months.flatMap((m) => Object.keys(m.total)))][0] ?? "INR";
            const sum = (k: "recurring" | "receivables" | "usual") =>
              x.months.map((m) => m[k][cur]?.minor ?? 0);
            return (
              <>
                <Chart
                  kind="bar"
                  stacked
                  label={t("Expected income by month")}
                  labels={x.months.map((m) => monthName(m.month))}
                  series={[
                    { name: t("Repeating bills"), values: sum("recurring") },
                    { name: t("Already owed"), values: sum("receivables") },
                    { name: t("What usually gets billed"), values: sum("usual") },
                  ]}
                  format={(n) => money({ minor: n, currency: cur })}
                  tick={(n) => money({ minor: n, currency: cur }, { compact: true })}
                  height={200}
                />
                <Table
                  label={t("Expected income by month")}
                  rows={x.months}
                  id={(m) => m.month}
                  columns={[
                    { id: "m", title: t("Month"), cell: (m) => monthName(m.month) },
                    {
                      id: "r",
                      title: t("Repeating"),
                      align: "right",
                      cell: (m) =>
                        m.recurring[cur] ? (
                          <FigureLink f={m.recurring[cur]} label={t("Repeating bills")} />
                        ) : (
                          "–"
                        ),
                    },
                    {
                      id: "o",
                      title: t("Owed"),
                      align: "right",
                      cell: (m) =>
                        m.receivables[cur] ? (
                          <FigureLink f={m.receivables[cur]} label={t("Already owed")} />
                        ) : (
                          "–"
                        ),
                    },
                    {
                      id: "u",
                      title: t("Usual"),
                      align: "right",
                      cell: (m) => (m.usual[cur] ? m.usual[cur] && money(m.usual[cur]) : "–"),
                      hide: "narrow",
                    },
                    {
                      id: "t",
                      title: t("Expected"),
                      align: "right",
                      cell: (m) => (m.total[cur] ? money(m.total[cur]) : "–"),
                    },
                  ]}
                />
                <details className="mt-4">
                  <summary className="cursor-pointer text-fg2">{t("What this rests on")}</summary>
                  <ul className="mt-2 list-disc pl-5 text-fg2">
                    {x.assumptions.map((a) => (
                      <li key={a}>{a}</li>
                    ))}
                  </ul>
                </details>
              </>
            );
          }}
        </Load>
      </Section>
      <Section title={t("Repeating bills, each month")}>
        <Load query={plans}>
          {(r) => {
            const [cur, m] = Object.entries(r.monthly)[0] ?? [];
            return cur && m ? (
              <p>
                {t("Running now: {plans}. Together they bring in {monthly} a month, {yearly} a year.", {
                  plans: r.plans,
                  monthly: money(m),
                  yearly: money(r.yearly[cur] ?? { minor: m.minor * 12, currency: cur }),
                })}
              </p>
            ) : (
              <p className="text-fg2">{t("No repeating bills are running.")}</p>
            );
          }}
        </Load>
      </Section>
    </>
  );
}
