/** What customers bring in and cost: profit by customer and service, what winning one cost, how many stay. */
import { useMemo, useState } from "react";
import type { Line } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Empty, Facts, Load, Section, Segmented, Table, money, percent } from "@/kit";
import { openPanel } from "@/shell/panel";
import { CountLink, FigureLink } from "./figures";
import { localDay } from "./parts";

type Span = "30" | "90" | "year";

function span(s: Span) {
  const now = new Date();
  const to = localDay(now);
  const from =
    s === "year"
      ? `${now.getFullYear()}-01-01`
      : localDay(new Date(now.getFullYear(), now.getMonth(), now.getDate() - (Number(s) - 1)));
  return { from, to };
}

export function Customers() {
  const [s, setS] = useState<Span>("90");
  const p = useMemo(() => span(s), [s]);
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

function Winning({ from, to }: { from: string; to: string }) {
  const e = useOp("money.customer_economics", { from, to }, { topics: ["money", "objects"] });
  return (
    <Load query={e}>
      {(x) => {
        const spend = Object.values(x.winning_spend);
        const each = Object.entries(x.cost_per_customer);
        return (
          <>
            <p className="mb-3 inline-block rounded-sm border border-line px-2 py-0.5 text-sm text-fg2">
              {t("An estimate")}
            </p>
            <Facts
              className="mb-4"
              rows={[
                [
                  t("Customers won"),
                  <CountLink key="w" n={x.won.n} ids={x.won.ids} label={t("Customers won")} />,
                ],
                [
                  t("Spent on marketing"),
                  spend.length ? (
                    <span key="s" className="flex flex-wrap gap-x-3">
                      {spend.map((f) => (
                        <FigureLink key={f.currency} f={f} label={t("Spent on marketing")} />
                      ))}
                    </span>
                  ) : (
                    t("Nothing recorded yet")
                  ),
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
            <details>
              <summary className="cursor-pointer text-fg2">{t("How this is worked out")}</summary>
              <ul className="mt-2 list-disc pl-5 text-fg2">
                {x.notes.map((n) => (
                  <li key={n}>{n}</li>
                ))}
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
