/** Every kind of money record as a list: what it is, for whom, when, where it stands, how much. */
import type { Object as Obj } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Empty, Load, StateLabel, Table, date, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { amountOf, useCustomers } from "./parts";
import { WORDS } from "./words";

export type ListKind = "invoice" | "offer" | "order" | "recurring_plan" | "payment" | "expense";

const SHAPE: Record<ListKind, { date: string; when: () => string; amount: string; panel: string }> = {
  invoice: { date: "issue_date", when: () => t("Issued"), amount: "total", panel: "invoice" },
  offer: { date: "valid_until", when: () => t("Good until"), amount: "total", panel: "doc" },
  order: { date: "ordered_on", when: () => t("Ordered"), amount: "total", panel: "doc" },
  recurring_plan: { date: "next_on", when: () => t("Next one"), amount: "total", panel: "doc" },
  payment: { date: "received_on", when: () => t("Received"), amount: "amount", panel: "doc" },
  expense: { date: "spent_on", when: () => t("Spent"), amount: "amount", panel: "doc" },
};
const NONE: Record<ListKind, () => string> = {
  invoice: () => t("No invoices yet"),
  offer: () => t("No offers yet"),
  order: () => t("No orders yet"),
  recurring_plan: () => t("No repeating bills yet"),
  payment: () => t("No payments recorded yet"),
  expense: () => t("No expenses recorded yet"),
};
const HINT: Record<ListKind, () => string> = {
  invoice: () => t("Use New, then Write an invoice. It stays a draft until you issue it."),
  offer: () => t("Write an offer when a customer asks for a price. When they say yes it becomes an order."),
  order: () =>
    t("An order is work a customer has agreed to. It comes from an offer, or use New to record one."),
  recurring_plan: () =>
    t("For a customer you bill every month, quarter or year. Use New, then Set up a repeating bill."),
  payment: () =>
    t("Payments appear when you record one on an invoice, or match a line of your bank statement."),
  expense: () => t("Use New, then Record an expense. Marketing costs feed what winning a customer costs."),
};
const day = (v: unknown) => (typeof v === "string" ? date(Date.parse(`${v}T00:00:00`)) : "–");

/** What to call a record. A recorded payment is never "Draft payment", whatever it was once called. */
export function nameOf(o: Obj, kind: ListKind): string {
  const draft = o.state === "draft" || o.title.startsWith("Draft") || !o.title;
  if (kind === "payment" && draft) {
    const m = amountOf(o, "amount");
    return m ? t("Payment of {amount}", { amount: money(m) }) : t("Payment");
  }
  if (kind === "invoice" && draft) return t("Draft invoice");
  if (kind === "offer" && draft) return t("Draft offer");
  if (kind === "order" && draft) return t("Draft order");
  return o.title || t("Untitled");
}

export function DocList({ kind }: { kind: ListKind }) {
  const shape = SHAPE[kind];
  const { byId } = useCustomers();
  const rows = useOp(
    "objects.query",
    { type: kind, sort: [{ field: "updated_at", dir: "desc" }], limit: 500 },
    { keep: true, topics: ["money", "objects"] },
  );
  return (
    <Load
      query={rows}
      isEmpty={(q) => !q.rows?.length}
      empty={<Empty title={NONE[kind]()}>{HINT[kind]()}</Empty>}
    >
      {(q) => (
        <Table
          label={t("Records")}
          rows={q.rows ?? []}
          id={(r) => r.id}
          className="max-h-[32rem]"
          onOpen={(r) => openPanel(shape.panel, r.id)}
          columns={[
            { id: "title", title: t("What"), cell: (r) => nameOf(r, kind), sort: (r) => nameOf(r, kind) },
            {
              id: "for",
              title: t("For"),
              cell: (r) => byId.get(String(r.fields.customer ?? "")) ?? "–",
              hide: "narrow",
            },
            {
              id: "date",
              title: shape.when(),
              cell: (r) => day(r.fields[shape.date]),
              sort: (r) => String(r.fields[shape.date] ?? ""),
              hide: "narrow",
            },
            {
              id: "state",
              title: t("State"),
              cell: (r) => (r.state ? <StateLabel state={r.state} words={WORDS} /> : null),
              hide: "narrow",
            },
            {
              id: "amount",
              title: t("Amount"),
              align: "right",
              cell: (r) => {
                const m = amountOf(r, shape.amount);
                return m ? money(m) : "–";
              },
              sort: (r) => amountOf(r, shape.amount)?.minor ?? 0,
            },
          ]}
          footer={{ amount: total(q.rows ?? [], shape.amount) }}
        />
      )}
    </Load>
  );
}

/** What the rows add up to, per currency, leaving out what does not count. */
function total(rows: Obj[], key: string) {
  const sums = new Map<string, number>();
  for (const r of rows) {
    const m = amountOf(r, key);
    if (
      m &&
      ![
        "void",
        "discarded",
        "draft",
        "withdrawn",
        "declined",
        "expired",
        "cancelled",
        "ended",
        "reversed",
        "bounced",
      ].includes(r.state ?? "")
    )
      sums.set(m.currency, (sums.get(m.currency) ?? 0) + m.minor);
  }
  return [...sums].map(([currency, minor]) => money({ minor, currency })).join(", ");
}
