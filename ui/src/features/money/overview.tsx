import { useState } from "react";
import type { Figure, Receivables, Summary } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Empty, ErrorNote, Input, Waiting, date, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { AddCustomer } from "../customers/add-customer";
import { FigureLink } from "./figures";
import { Goal } from "./goal";
import { useCustomers } from "./parts";
import { type Basis, bucketFigures, hasActivity, less, overdue } from "./totals";

const day = (v: string) => date(Date.parse(v + "T00:00:00"));

export function Overview({
  bank,
  write,
  invoices,
}: {
  bank: () => void;
  write: () => void;
  invoices: () => void;
}) {
  // The engine's month follows the workspace clock, even on a travelling owner's device.
  const summary = useOp("money.summary", {}, { topics: ["objects", "privacy"] });
  const due = useOp("money.receivables", {}, { topics: ["objects", "privacy"] });
  const { byId, loading, error } = useCustomers();
  const failure = summary.error ? summary : due.error ? due : null;
  if (failure?.error) return <ErrorNote error={failure.error} onRetry={() => void failure.refetch()} />;
  if (!summary.data || !due.data) return <Waiting rows={3} />;
  const s = summary.data;
  const r = due.data;
  const active = hasActivity(s) || r.invoices.length > 0;
  return (
    <div className="@container">
      {active && (
        <>
          <dl className="grid gap-x-6 gap-y-5 border-b border-line pb-5 pt-1 @min-[36rem]:grid-cols-3">
            <Metric
              label={t("Cash received")}
              figures={less(s.received, s.refunded)}
              basis="cash"
              note={Object.keys(s.refunded).length ? t("This month, after refunds") : t("This month")}
            />
            <Metric label={t("Still owed")} figures={r.total} basis="balance" note={t("All open invoices")} />
            <Metric label={t("Spent")} figures={s.expenses} basis="amount" note={t("This month")} />
          </dl>
          <Billing summary={s} />
        </>
      )}
      <Unmatched bank={bank} />
      {r.invoices.length > 0 && <OpenInvoices report={r} names={byId} />}
      {error && <ErrorNote error={error} />}
      {!active && !loading && !error && (
        <QuietMonth hasCustomers={byId.size > 0} write={write} invoices={invoices} />
      )}
      <Goal />
    </div>
  );
}

function QuietMonth({
  hasCustomers,
  write,
  invoices,
}: {
  hasCustomers: boolean;
  write: () => void;
  invoices: () => void;
}) {
  const canWrite = useMay("money.invoice_create");
  const canCreate = useMay("objects.create");
  const canAdd = useHas("objects.create") && canCreate;
  const drafts = useOp(
    "objects.query",
    { type: "invoice", where: [{ field: "state", op: "eq", value: "draft" }], limit: 1 },
    { topics: ["money", "privacy"] },
  );
  if (drafts.error) return <ErrorNote error={drafts.error} onRetry={() => void drafts.refetch()} />;
  if (!drafts.data) return <Waiting rows={1} />;
  const draft = drafts.data.rows?.[0];
  if (draft)
    return (
      <Empty
        title={tn(drafts.data.total, "One invoice is still a draft.", "{n} invoices are still drafts.")}
        action={
          drafts.data.total === 1 ? (
            <Button onClick={() => openPanel("invoice", draft.id)}>{t("Open draft invoice")}</Button>
          ) : (
            <Button onClick={invoices}>{t("View invoices")}</Button>
          )
        }
      />
    );
  return (
    <Empty
      title={t("No payments or expenses this month and no open invoices.")}
      action={
        hasCustomers
          ? canWrite && <Button onClick={write}>{t("Write an invoice")}</Button>
          : canAdd && <FirstCustomer />
      }
    />
  );
}

function FirstCustomer() {
  const [adding, setAdding] = useState(false);
  const read = useMay("objects.type_get");
  const schema = useHas("objects.type_get") && read;
  const kind = useOp(
    "objects.type_get",
    { name: "customer" },
    { enabled: schema && adding, topics: ["object_types", "devices"] },
  );
  return (
    <>
      <Button onClick={() => setAdding(true)}>{t("Add a customer")}</Button>
      {adding &&
        (schema && !kind.error && !kind.data ? (
          <Waiting rows={1} />
        ) : (
          <AddCustomer
            type="customer"
            kind={schema && !kind.error ? kind.data : undefined}
            close={() => setAdding(false)}
          />
        ))}
    </>
  );
}

function Unmatched({ bank }: { bank: () => void }) {
  const may = useMay("money.bank_lines");
  const has = useHas("money.bank_lines");
  const q = useOp(
    "money.bank_lines",
    { state: "unmatched" },
    { enabled: may && has, topics: ["money", "objects", "privacy"] },
  );
  if (!may || !has) return null;
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  const credits = q.data?.filter((l) => l.amount_minor > 0);
  const first = credits?.[0];
  if (!first || !credits) return null;
  return (
    <div className="my-4 flex flex-wrap items-center justify-between gap-2 border-l-2 border-warn pl-3">
      <p className="nums min-w-0 flex-1 basis-60 wrap-anywhere text-fg2">
        {credits.length === 1
          ? t("Unmatched bank credit of {amount}. Invoice balances are unchanged.", {
              amount: money({ minor: first.amount_minor, currency: first.currency }),
            })
          : t("{n} unmatched bank credits. Invoice balances are unchanged.", { n: credits.length })}
      </p>
      <Button size="sm" onClick={bank}>
        {t("Review statement")}
      </Button>
    </div>
  );
}

function Metric({
  label,
  figures,
  basis,
  note,
}: {
  label: string;
  figures: Summary["received"];
  basis: Basis;
  note: string;
}) {
  const values = Object.values(figures);
  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 @min-[36rem]:block">
      <dt className="font-medium text-fg2">{label}</dt>
      <dd className="nums col-start-2 row-span-2 row-start-1 my-1 flex max-w-[55cqw] flex-col items-end gap-1 text-xl font-semibold tracking-tight wrap-anywhere @min-[36rem]:max-w-full @min-[36rem]:items-start @min-[36rem]:text-2xl @min-[48rem]:text-3xl">
        {values.length ? (
          values.map((f) => <FigureLink key={f.currency} label={label} f={f} basis={basis} />)
        ) : (
          <span className="text-mute">
            <span aria-hidden>–</span>
            <span className="sr-only">{t("Nothing recorded yet")}</span>
          </span>
        )}
      </dd>
      <dd className="col-start-1 text-sm text-mute">{note}</dd>
    </div>
  );
}

function Amounts({ label, values, basis }: { label: string; values: Figure[]; basis: Basis }) {
  return (
    <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 py-1">
      <dt className="text-fg2">{label}</dt>
      <dd className="nums ml-auto flex min-w-0 flex-wrap justify-end gap-x-3 font-medium wrap-anywhere">
        {values.map((f) => (
          <FigureLink key={f.currency} label={label} f={f} basis={basis} />
        ))}
      </dd>
    </div>
  );
}

function Billing({ summary: s }: { summary: Summary }) {
  const billed = Object.values(less(s.billed, s.credited));
  const rows: [string, Summary["received"], Basis][] = [
    [t("Billed, before tax"), s.billed, "taxable"],
    [t("Taken back by credit notes"), s.credited, "taxable"],
    [t("Earned this month"), s.earned, "billed"],
    [t("Earned less expenses"), s.profit, "profit"],
    [t("Cleared payments"), s.received, "amount"],
    [t("Paid back"), s.refunded, "amount"],
    [t("Tax deducted by customers"), s.tds, "tds"],
  ];
  if (!rows.some(([, figures]) => Object.keys(figures).length)) return null;
  return (
    <div className="border-b border-line py-3">
      {billed.length > 0 && (
        <dl>
          <Amounts label={t("Net billed before tax")} values={billed} basis="billed" />
        </dl>
      )}
      <details>
        <summary className="cursor-pointer py-1 text-sm text-fg2">
          {t("Monthly breakdown")} · {day(s.from)} – {day(s.to)}
        </summary>
        <dl className="mt-2 divide-y divide-line">
          {rows.map(
            ([label, figures, basis]) =>
              Object.keys(figures).length > 0 && (
                <Amounts key={label} label={label} values={Object.values(figures)} basis={basis} />
              ),
          )}
        </dl>
      </details>
    </div>
  );
}

const buckets = [
  ["not_due", "Not yet due"],
  ["1_30", "1 to 30 days late"],
  ["31_60", "31 to 60 days late"],
  ["61_90", "61 to 90 days late"],
  ["over_90", "Over 90 days late"],
] as const;

function OpenInvoices({ report, names }: { report: Receivables; names: Map<string, string> }) {
  const [filter, setFilter] = useState("");
  const [limit, setLimit] = useState(10);
  const search = filter.trim().toLowerCase();
  const rows = report.invoices.filter(
    (o) => !search || [names.get(o.customer ?? ""), o.number].some((v) => v?.toLowerCase().includes(search)),
  );
  const late = Object.values(overdue(report));
  return (
    <section className="mt-6" aria-label={t("Open invoices")}>
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-lg font-semibold">{t("Open invoices")}</h2>
        <Input
          type="search"
          aria-label={t("Find a customer or invoice")}
          placeholder={t("Find a customer or invoice")}
          className="max-w-60"
          value={filter}
          onChange={(e) => {
            setFilter(e.target.value);
            setLimit(10);
          }}
        />
      </div>
      {!search && late.length > 0 && (
        <dl className="mb-2 text-warn">
          <Amounts label={t("Overdue")} values={late} basis="balance" />
        </dl>
      )}
      <ul className="divide-y divide-line border-y border-line">
        {rows.slice(0, limit).map((o) => {
          const name = names.get(o.customer ?? "");
          return (
            <li key={o.invoice}>
              <button
                type="button"
                className="grid w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 rounded-sm py-3 text-left wrap-anywhere hover:bg-hover @min-[32rem]:grid-cols-[minmax(0,1fr)_10rem_minmax(8rem,auto)]"
                onClick={() => openPanel("invoice", o.invoice)}
              >
                <span className="font-medium">
                  {name ?? o.number ?? t("Invoice")}
                  {name && o.number && (
                    <span className="nums block text-sm font-normal text-mute">{o.number}</span>
                  )}
                </span>
                <span className="nums col-start-1 row-start-2 text-sm text-fg2 @min-[32rem]:col-auto @min-[32rem]:row-auto">
                  {o.due_date ? t("Due {date}", { date: day(o.due_date) }) : t("No due date")}
                  {o.days_late > 0 && (
                    <span className="block text-warn">{tn(o.days_late, "1 day late", "{n} days late")}</span>
                  )}
                </span>
                <span className="nums col-start-2 row-span-2 row-start-1 max-w-[40cqw] text-right font-semibold @min-[32rem]:col-auto @min-[32rem]:row-auto">
                  {money(o)}
                </span>
              </button>
            </li>
          );
        })}
      </ul>
      {!rows.length && (
        <p role="status" className="py-4 text-fg2">
          {t("No matching invoices")}
        </p>
      )}
      {limit < rows.length && (
        <Button kind="ghost" size="sm" className="mt-2" onClick={() => setLimit(limit + 10)}>
          {t("Show more invoices")}
        </Button>
      )}
      {!search && (
        <details className="mt-3">
          <summary className="cursor-pointer text-sm text-fg2">{t("Owed to you by how late it is")}</summary>
          <dl className="mt-2 divide-y divide-line">
            {buckets.map(([key, label]) => {
              const values = bucketFigures(report, key);
              return (
                values.length > 0 && <Amounts key={key} label={t(label)} values={values} basis="balance" />
              );
            })}
          </dl>
        </details>
      )}
    </section>
  );
}
