/** One offer, order, repeating plan or expense: what it says, and the next thing to do with it. */
import { useState } from "react";
import { PaymentReviews } from "../careers/payment-review";
import type { Object as Obj } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Facts, Load, StateLabel, confirm, date } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { KINDS, amountOf, showAmount, useBuyer } from "./parts";
import { ClearedPaymentActions } from "./payment-refund";
import { nameOf } from "./lists";
import { OfferForm } from "./offer";
import { SaleTrail, OrderInvoices } from "./sale-trail";
import { WORDS } from "./words";

type Line = { description: string; qty: number; unit_minor: number; total: number };
const day = (v: unknown) =>
  typeof v === "string" ? date(Date.parse(`${v}T00:00:00`), { year: true }) : null;

export default function DocPanel({ id }: PanelProps) {
  const doc = useOp("objects.get", { id }, { topics: ["money", "objects", "privacy"] });
  return (
    <Panel
      title={
        !doc.error && doc.data
          ? doc.data.type === "payment" || doc.data.type === "offer"
            ? nameOf(doc.data, doc.data.type)
            : doc.data.title || (KINDS[doc.data.type]?.() ?? t("Record"))
          : t("Record")
      }
    >
      {doc.error ? (
        <ErrorNote error={doc.error} onRetry={() => void doc.refetch()} />
      ) : (
        <Load query={doc}>{(o) => <Doc key={o.id} o={o} />}</Load>
      )}
    </Panel>
  );
}

function Doc({ o }: { o: Obj }) {
  const who = useBuyer(o);
  const lines = (Array.isArray(o.fields.lines) ? o.fields.lines : []) as Line[];
  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-center gap-3">
        <span className="text-mute">{KINDS[o.type]?.()}</span>
        {o.state && <StateLabel state={o.state} words={WORDS} />}
        <span className="nums text-xl font-semibold">
          {showAmount(
            o,
            o.type === "expense" || o.type === "payment" || o.type === "refund" ? "amount" : "total",
          )}
        </span>
      </div>
      {o.type === "payment" && o.fields.method === "payment_link" && (
        <PaymentReviews key={o.id} payment={o.id} />
      )}
      <Actions o={o} />
      <SaleTrail record={o} />
      <Facts
        rows={[
          [t("For"), who],
          [t("Document number"), o.fields.number as string | undefined],
          [t("Good until"), day(o.fields.valid_until)],
          [t("Ordered"), day(o.fields.ordered_on)],
          [t("Spent"), day(o.fields.spent_on)],
          [t("Next one"), day(o.fields.next_on)],
          [t("Ends"), day(o.fields.ends_on)],
          [t("Every"), o.fields.every ? everyWords(String(o.fields.every)) : null],
          [t("Paid to"), o.fields.vendor as string | undefined],
          [t("Received"), day(o.fields.received_on)],
          [t("Paid back"), day(o.fields.refunded_on)],
          [t("Issued"), day(o.fields.issue_date)],
          [t("Amount before tax"), amountOf(o, "taxable") && showAmount(o, "taxable")],
          [
            t("Tax deducted by customers"),
            o.type === "payment" && amountOf(o, "tds")?.minor ? showAmount(o, "tds") : null,
          ],
          [
            t("Reference"),
            o.type === "payment" || o.type === "refund" ? (o.fields.reference as string | undefined) : null,
          ],
          [t("Category"), o.fields.category ? String(o.fields.category) : null],
          [t("Invoiced before tax, including drafts"), o.type === "order" ? showAmount(o, "invoiced") : null],
        ]}
      />
      {lines.length > 0 && (
        <section aria-label={t("Lines")}>
          <ul className="divide-y divide-line border-y border-line">
            {lines.map((l, i) => (
              <li key={i} className="flex items-baseline justify-between gap-4 py-2">
                <span className="min-w-0 text-pretty [overflow-wrap:anywhere]">{l.description}</span>
                <span className="nums shrink-0 text-mute">× {l.qty}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

export const everyWords = (v: string) =>
  v === "year" ? t("Every year") : v === "quarter" ? t("Every three months") : t("Every month");

/** What the person may do next, from the record's own state. */
function Actions({ o }: { o: Obj }) {
  const [editing, setEditing] = useState<Obj | null>(null);
  const review = { id: o.id, version: o.version };
  const send = useAction("money.offer_send");
  const accept = useAction("money.offer_accept", {
    onSuccess: (order) => openPanel("doc", order.id),
  });
  const offerStep = useAction("money.offer_step");
  const orderStep = useAction("money.order_step");
  const planStep = useAction("money.recurring_step");
  const payStep = useAction("money.payment_step");
  const bill = useAction("money.invoice_create", { onSuccess: (inv) => openPanel("invoice", inv.id) });
  const mayOffer = useMay("money.offer_send");
  const mayEdit = useMay("money.offer_save");
  const mayAccept = useMay("money.offer_accept");
  const mayStep = useMay("money.offer_step");
  const mayOrder = useMay("money.order_step");
  const mayBill = useMay("money.invoice_create");
  const mayPlan = useMay("money.recurring_step");
  const s = o.state ?? "";
  const invoiced = amountOf(o, "invoiced")?.minor ?? 0;
  const ask = async (title: string, about: string, action: string) => confirm({ title, about, action });
  return (
    <div className="flex flex-wrap gap-2">
      {editing && <OfferForm draft={editing} close={() => setEditing(null)} />}
      {o.type === "offer" && s === "draft" && mayEdit && (
        <Button onClick={() => setEditing(o)}>{t("Correct the offer")}</Button>
      )}
      {o.type === "offer" && s === "accepted" && typeof o.fields.order === "string" && (
        <Button onClick={() => openPanel("doc", String(o.fields.order))}>{t("Open order")}</Button>
      )}
      {o.type === "offer" && s === "draft" && (
        <Button
          kind="primary"
          busy={send.isPending}
          why={!mayOffer && t("Only people who manage money can do this")}
          onClick={() => send.mutate(review)}
        >
          {t("Mark as sent")}
        </Button>
      )}
      {o.type === "offer" && (s === "draft" || s === "sent") && (
        <Button
          kind={s === "sent" ? "primary" : "plain"}
          busy={accept.isPending}
          why={!mayAccept && t("Only people who manage money can do this")}
          onClick={async () => {
            if (
              await ask(
                t("They said yes?"),
                t("This turns the offer into an order at the same prices."),
                t("Yes, make the order"),
              )
            )
              accept.mutate(review);
          }}
        >
          {t("They said yes")}
        </Button>
      )}
      {o.type === "offer" && s === "sent" && mayStep && (
        <>
          <Button
            busy={offerStep.isPending}
            onClick={() => offerStep.mutate({ ...review, event: "decline" })}
          >
            {t("They said no")}
          </Button>
          {mayEdit && (
            <Button
              busy={offerStep.isPending}
              onClick={() => offerStep.mutate({ ...review, event: "revise" }, { onSuccess: setEditing })}
            >
              {t("Change it")}
            </Button>
          )}
        </>
      )}
      {o.type === "offer" && mayStep && (s === "draft" || s === "sent") && (
        <Button
          kind="plain"
          busy={offerStep.isPending}
          onClick={async () => {
            if (await ask(t("Take this offer back?"), t("It cannot be sent again."), t("Take it back")))
              offerStep.mutate({ ...review, event: "withdraw" });
          }}
        >
          {t("Take it back")}
        </Button>
      )}
      {o.type === "order" && <OrderInvoices order={o} />}
      {o.type === "order" &&
        (s === "open" || s === "delivered") &&
        invoiced < (amountOf(o, "taxable")?.minor ?? 0) && (
          <Button
            kind="primary"
            busy={bill.isPending}
            why={!mayBill && t("Only people who manage money can do this")}
            onClick={() => bill.mutate({ order: o.id, part: invoiced ? { kind: "final" } : undefined })}
          >
            {invoiced ? t("Invoice the remaining amount") : t("Write the invoice")}
          </Button>
        )}
      {o.type === "order" && s === "open" && (
        <Button
          busy={orderStep.isPending}
          why={!mayOrder && t("Only people who manage money can do this")}
          onClick={() => orderStep.mutate({ id: o.id, event: "deliver" })}
        >
          {t("Mark delivered")}
        </Button>
      )}
      {o.type === "order" && s === "delivered" && (
        <>
          <Button busy={orderStep.isPending} onClick={() => orderStep.mutate({ id: o.id, event: "close" })}>
            {t("Close it")}
          </Button>
          <Button busy={orderStep.isPending} onClick={() => orderStep.mutate({ id: o.id, event: "reopen" })}>
            {t("Reopen it")}
          </Button>
        </>
      )}
      {o.type === "order" && s === "open" && (
        <Button
          busy={orderStep.isPending}
          onClick={async () => {
            if (await ask(t("Call this order off?"), t("It cannot be opened again."), t("Call it off")))
              orderStep.mutate({ id: o.id, event: "cancel" });
          }}
        >
          {t("Call it off")}
        </Button>
      )}
      {o.type === "payment" && s === "pending" && (
        <>
          <Button
            kind="primary"
            busy={payStep.isPending}
            onClick={() => payStep.mutate({ id: o.id, event: "clear" })}
          >
            {t("The cheque cleared")}
          </Button>
          <Button busy={payStep.isPending} onClick={() => payStep.mutate({ id: o.id, event: "bounce" })}>
            {t("The cheque bounced")}
          </Button>
        </>
      )}
      {o.type === "payment" && s === "cleared" && <ClearedPaymentActions key={o.id} payment={o} />}
      {o.type === "recurring_plan" && s === "active" && (
        <Button
          busy={planStep.isPending}
          why={!mayPlan && t("Only people who manage money can do this")}
          onClick={() => planStep.mutate({ id: o.id, event: "pause" })}
        >
          {t("Pause")}
        </Button>
      )}
      {o.type === "recurring_plan" && s === "paused" && (
        <Button
          kind="primary"
          busy={planStep.isPending}
          onClick={() => planStep.mutate({ id: o.id, event: "resume" })}
        >
          {t("Resume")}
        </Button>
      )}
      {o.type === "recurring_plan" && s !== "ended" && (
        <Button
          busy={planStep.isPending}
          onClick={async () => {
            if (
              await ask(
                t("End this plan?"),
                t("No more invoices are raised. It cannot be started again."),
                t("End it"),
              )
            )
              planStep.mutate({ id: o.id, event: "end" });
          }}
        >
          {t("End it")}
        </Button>
      )}
    </div>
  );
}
