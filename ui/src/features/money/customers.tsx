/** What customers bring in and cost: profit by customer and service, what winning one cost, how many stay. */
import { useMemo, useState } from "react";
import type { Count, Economics, Line, Summary } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Empty, ErrorNote, Facts, Load, Section, Segmented, Table, money, percent } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { CountLink, FigureLink } from "./figures";
import { less } from "./totals";

type Span = "30" | "90" | "year";

function span(s: Span, timeZone: string) {
  const to = new Intl.DateTimeFormat("en-CA", { timeZone }).format(Date.now());
  const start = new Date(to);
  if (s !== "year") start.setUTCDate(start.getUTCDate() - (Number(s) - 1));
  const from = s === "year" ? to.slice(0, 4) + "-01-01" : start.toISOString().slice(0, 10);
  return { from, to };
}

export function Customers() {
  const [s, setS] = useState<Span>("90");
  const { timezone } = useWorkspace();
  const p = useMemo(() => span(s, timezone), [s, timezone]);
  return (
    <>
      <Section title={t("Winning and keeping customers")}>
        <div className="mb-3">
          <Segmented
            label={t("Period")}
            value={s}
            onChange={setS}
            options={[
              { value: "30", label: t("30 days") },
              { value: "90", label: t("90 days") },
              { value: "year", label: t("This year") },
            ]}
          />
        </div>
        <Winning from={p.from} to={p.to} />
      </Section>
      <Section title={t("Profit by customer")}>
        <ByCustomer from={p.from} to={p.to} />
      </Section>
      <Section title={t("Profit by service")}>
        <ByService from={p.from} to={p.to} />
      </Section>
    </>
  );
}

function Amounts({
  figures,
  label,
  basis,
}: {
  figures: Summary["received"];
  label: string;
  basis: "cash" | "billed" | "amount";
}) {
  const all = Object.values(figures);
  return all.length ? (
    <span className="flex flex-wrap gap-x-3">
      {all.map((f) => (
        <FigureLink key={f.currency} f={f} label={label} basis={basis} />
      ))}
    </span>
  ) : (
    t("Nothing recorded yet")
  );
}

function Winning({ from, to }: { from: string; to: string }) {
  const canRead = useMay("money.summary");
  const topics = ["money", "objects", "privacy", "devices"];
  const e = useOp("money.customer_economics", { from, to }, { topics });
  const summary = useOp("money.summary", { from, to }, { topics, enabled: canRead });
  if (e.error) return <ErrorNote error={e.error} onRetry={() => void e.refetch()} />;
  return (
    <Load query={e}>
      {(x: Economics & { first_paid?: Count }) => {
        const each = Object.entries(x.cost_per_customer);
        return (
          <>
            <p className="mb-3 inline-block rounded-sm border border-line px-2 py-0.5 text-sm text-fg2">
              {t("An estimate")}
            </p>
            <p className="mb-3 text-sm text-fg2">
              {t(
                "We count each customer once, when you issue their first invoice. They may still owe you money.",
              )}
            </p>
            <Facts
              className="mb-4"
              rows={[
                [
                  t("Customers won"),
                  <CountLink key="w" n={x.won.n} ids={x.won.ids} label={t("Customers won")} />,
                ],
                [
                  t("Customers who paid for the first time"),
                  x.first_paid && (
                    <CountLink
                      key="p"
                      n={x.first_paid.n}
                      ids={x.first_paid.ids}
                      label={t("Customers who paid for the first time")}
                    />
                  ),
                ],
                [
                  t("Spent on marketing"),
                  <Amounts
                    key="s"
                    figures={x.winning_spend}
                    label={t("Spent on marketing")}
                    basis="amount"
                  />,
                ],
                [
                  t("Cost of winning one customer"),
                  each.length
                    ? each.map(([currency, minor]) => money({ minor, currency })).join(", ")
                    : x.won.n === 0
                      ? t("No customers were won in this period")
                      : "–",
                ],
                [
                  t("Customers from the period before"),
                  <CountLink
                    key="b"
                    n={x.kept.before.n}
                    ids={x.kept.before.ids}
                    label={t("Customers from the period before")}
                  />,
                ],
                [
                  t("Of those, who stayed"),
                  <CountLink
                    key="k"
                    n={x.kept.stayed.n}
                    ids={x.kept.stayed.ids}
                    label={t("Of those, who stayed")}
                  />,
                ],
                [
                  t("Share who stayed"),
                  x.kept.rate_bps == null
                    ? t("Nobody was invoiced before, so there is nothing to compare")
                    : percent(x.kept.rate_bps / 10_000),
                ],
              ]}
            />
            <p className="mb-3 text-sm text-fg2">
              {t(
                "Cost per customer is marketing spend divided by customers first invoiced. Marketing is already included in expenses.",
              )}
            </p>
            {canRead &&
              (summary.error ? (
                <ErrorNote error={summary.error} onRetry={() => void summary.refetch()} />
              ) : (
                <Load query={summary}>
                  {(s) => (
                    <>
                      <h3 className="mb-1 font-semibold">{t("All customers in this period")}</h3>
                      <Facts
                        className="mb-2"
                        rows={[
                          [
                            t("Net billed before tax"),
                            <Amounts
                              key="billed"
                              label={t("Net billed before tax")}
                              figures={less(s.billed, s.credited)}
                              basis="billed"
                            />,
                          ],
                          [
                            t("Cash after refunds"),
                            <Amounts
                              key="cash"
                              label={t("Cash after refunds")}
                              figures={less(s.received, s.refunded)}
                              basis="cash"
                            />,
                          ],
                        ]}
                      />
                      <p className="mb-3 text-sm text-fg2">
                        {t(
                          "Billing uses invoice dates and subtracts credit notes. Cash uses cleared payments by date received, including tax, less refunds.",
                        )}
                      </p>
                    </>
                  )}
                </Load>
              ))}
            <details>
              <summary className="cursor-pointer text-fg2">{t("How this is worked out")}</summary>
              <ul className="mt-2 list-disc pl-5 text-fg2">
                <li>
                  {t(
                    "We count the first cleared payment for each named customer, even a part payment. Refunds reduce cash but do not change that first date.",
                  )}
                </li>
                <li>
                  {t(
                    "Only expenses marked as marketing count towards the estimate. A sale may come later than the expense.",
                  )}
                </li>
                <li>
                  {t(
                    "Customers who stayed were invoiced both in this period and in the previous period of the same length.",
                  )}
                </li>
              </ul>
            </details>
          </>
        );
      }}
    </Load>
  );
}

function lines(rows: Line[], open: (r: Line) => void, name: string) {
  return (
    <Table
      label={name}
      rows={rows}
      id={(r) => (r.id || r.title) + ":" + r.currency}
      className="max-h-[28rem]"
      onOpen={open}
      columns={[
        { id: "t", title: name, cell: (r) => r.title || t("Not said"), sort: (r) => r.title },
        {
          id: "e",
          title: t("Earned"),
          align: "right",
          cell: (r) =>
            r.earned.ids.length ? <FigureLink f={r.earned} label={t("Earned")} /> : money(r.earned),
          sort: (r) => r.earned.minor,
        },
        {
          id: "c",
          title: t("Costs"),
          align: "right",
          cell: (r) => (r.costs.ids.length ? <FigureLink f={r.costs} label={t("Costs")} /> : money(r.costs)),
          sort: (r) => r.costs.minor,
          hide: "narrow",
        },
        {
          id: "p",
          title: t("Profit"),
          align: "right",
          cell: (r) => money({ minor: r.profit, currency: r.currency }),
          sort: (r) => r.profit,
        },
        {
          id: "m",
          title: t("Margin"),
          align: "right",
          cell: (r) => (r.margin_bps == null ? "–" : percent(r.margin_bps / 10_000)),
          hide: "medium",
        },
      ]}
    />
  );
}

function ByCustomer({ from, to }: { from: string; to: string }) {
  const q = useOp("money.profit_by_customer", { from, to }, { topics: ["money", "objects"] });
  return (
    <Load
      query={q}
      isEmpty={(r) => r.length === 0}
      empty={<Empty title={t("Nothing billed or spent in this period")} />}
    >
      {(rows) => lines(rows, (r) => r.id && openPanel("customer", r.id), t("Customer"))}
    </Load>
  );
}

function ByService({ from, to }: { from: string; to: string }) {
  const q = useOp("money.unit_economics", { from, to }, { topics: ["money", "objects"] });
  return (
    <Load
      query={q}
      isEmpty={(r) => r.by_service.length === 0}
      empty={
        <Empty title={t("No services named on your invoices yet")}>
          {t("Name the service on a line and it shows here.")}
        </Empty>
      }
    >
      {(x) => lines(x.by_service, () => {}, t("Service"))}
    </Load>
  );
}
