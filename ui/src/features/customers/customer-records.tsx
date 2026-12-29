import { useRef, useState } from "react";
import type { Object as Obj } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, List, Load, Row, StateLabel, type StateWords, date, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { CustomerPaymentHistory } from "../careers/payment-review";
import { amountOf } from "../money/parts";
import { WORDS as MONEY } from "../money/words";
import { placeOf } from "../records/kinds";
import { PlanEditor } from "./plan-editor";
import { editablePlan } from "./plan-terms";
import { LEAD_STATES, leadSource } from "./words";

const states: StateWords = {
  ...MONEY,
  ...LEAD_STATES,
  signed: ["done", "Signed"],
  cancelled: ["quiet", "Cancelled"],
};

function detail(o: Obj) {
  const f = o.fields;
  if (o.type === "lead") return [leadSource(f.source), f.company].filter(Boolean).join(" · ");
  if (o.type === "recurring_plan") {
    if (f.every === "year") return t("Every year");
    if (f.every === "quarter") return t("Every three months");
    if (f.every === "month") return t("Every month");
  }
  const day = (v: unknown) =>
    typeof v === "string" ? date(Date.parse(`${v}T00:00:00`), { year: true }) : null;
  if (o.type === "payment") return day(f.received_on);
  const start = day(f.starts_on);
  const end = day(f.ends_on);
  if (start && end) return `${start} – ${end}`;
  if (start) return t("Starts {date}", { date: start });
  if (end) return t("Ends {date}", { date: end });
  return null;
}

const amounts: Record<string, string> = { payment: "amount", contract: "value", recurring_plan: "total" };

function RecordRow({ record, edit }: { record: Obj; edit?: (opener: HTMLButtonElement) => void }) {
  const { type, fields, state, id } = record;
  const field = amounts[type];
  const amount = field && amountOf(record, field);
  const sub = detail(record);
  const reference = typeof fields.reference === "string" && fields.reference.trim();
  const title = type === "payment" ? reference || t("Payment") : record.title;
  return (
    <Row
      stack
      title={title}
      sub={sub && <span className="wrap-anywhere">{sub}</span>}
      meta={
        <>
          {state && <StateLabel state={state} words={states} />}
          {amount && <span className="nums">{money(amount)}</span>}
        </>
      }
      actions={
        edit && (
          <Button
            size="sm"
            aria-label={t("Edit terms for {plan}", { plan: title })}
            onClick={(e) => edit(e.currentTarget)}
          >
            {t("Edit terms")}
          </Button>
        )
      }
      showActions
      onOpen={() => openPanel(placeOf(record), id)}
    >
      {type === "payment" && fields.method === "payment_link" && <CustomerPaymentHistory payment={id} />}
    </Row>
  );
}

const pageSize = 5;

function Records({
  customer,
  type,
  title,
  empty,
  mayEdit,
}: {
  customer: Obj;
  type: "lead" | "contract" | "recurring_plan" | "payment";
  title: string;
  empty: string;
  mayEdit?: boolean;
}) {
  const [offset, setOffset] = useState(0);
  const [editing, setEditing] = useState<{ plan: Obj; reloads: number } | null>(null);
  const editOpener = useRef<HTMLButtonElement | null>(null);
  // Leads have no customer field. Only follow direct links, in either direction.
  // A link to a lead never assigns its payments or agreements to this customer.
  const leads =
    type === "lead" ? [...new Set(customer.links?.filter((l) => l.type === "lead").map((l) => l.id))] : null;
  // Page the links themselves so the ID filter stays bounded even for large lists.
  const ids = leads?.slice(offset, offset + pageSize);
  const q = useOp(
    "objects.query",
    {
      type,
      where: ids
        ? [{ field: "id", op: "in", value: ids }]
        : [{ field: "customer", op: "eq", value: customer.id }],
      sort: [{ field: type === "payment" ? "received_on" : "updated_at", dir: "desc" }],
      limit: pageSize,
      offset: ids ? 0 : offset,
    },
    { enabled: !ids || ids.length > 0, topics: ["money"] },
  );
  const total = leads?.length ?? q.data?.total ?? 0;
  const none = (
    <p className="text-sm text-mute">{offset || total ? t("No current records on this page.") : empty}</p>
  );
  return (
    <section aria-label={title}>
      <h3 className="mb-1 font-semibold">{title}</h3>
      {ids?.length === 0 ? (
        none
      ) : q.error ? (
        <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
      ) : (
        <Load query={q} rows={1}>
          {({ rows }) =>
            rows?.length ? (
              <List>
                {rows.map((record) => (
                  <RecordRow
                    key={record.id}
                    record={record}
                    edit={
                      mayEdit && editablePlan(record, customer.id)
                        ? (button) => {
                            editOpener.current = button;
                            setEditing({ plan: record, reloads: 0 });
                          }
                        : undefined
                    }
                  />
                ))}
              </List>
            ) : (
              none
            )
          }
        </Load>
      )}
      {(offset > 0 || total > pageSize) && (
        <div className="mt-1 flex gap-2">
          <Button size="sm" disabled={!offset} onClick={() => setOffset(offset - pageSize)}>
            {t("Previous")}
          </Button>
          <Button
            size="sm"
            disabled={offset + pageSize >= total}
            onClick={() => setOffset(offset + pageSize)}
          >
            {t("Next")}
          </Button>
        </div>
      )}
      {editing && mayEdit && (
        <PlanEditor
          key={`${editing.plan.id}:${editing.reloads}`}
          plan={editing.plan}
          customer={customer.id}
          returnTo={editOpener}
          reload={(plan) => setEditing({ plan, reloads: editing.reloads + 1 })}
          close={() => setEditing(null)}
          saved={() => {
            setEditing(null);
            void q.refetch();
          }}
        />
      )}
    </section>
  );
}

export function CustomerRecords({ customer }: { customer: Obj }) {
  const hasSave = useHas("money.recurring_save");
  const maySave = useMay("money.recurring_save");
  return (
    <>
      <Records
        customer={customer}
        type="lead"
        title={t("Linked leads and sources")}
        empty={t("No linked leads to show.")}
      />
      <Records
        customer={customer}
        type="contract"
        title={t("Contracts")}
        empty={t("No contracts recorded for this customer.")}
      />
      <Records
        customer={customer}
        type="recurring_plan"
        title={t("Repeating bills")}
        empty={t("No repeating bills yet")}
        mayEdit={hasSave && maySave}
      />
      <Records
        customer={customer}
        type="payment"
        title={t("Payment records")}
        empty={t("No payments recorded for this customer.")}
      />
    </>
  );
}
