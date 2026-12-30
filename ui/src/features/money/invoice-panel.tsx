import { useState } from "react";
import type { Money, Object as Obj } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Checkbox,
  Dialog,
  ErrorNote,
  Facts,
  Field,
  Input,
  Load,
  MoneyInput,
  StateLabel,
  confirm,
  date,
  money,
} from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { PaperCheck, PaperFile } from "./paper";
import { useCan } from "@/shell/role";
import { amountOf as amount, useBuyer } from "./parts";
import { SaleTrail } from "./sale-trail";
import { WORDS } from "./words";

type Line = { description: string; qty: number; unit_minor: number; total: number };
const day = (v: unknown) =>
  typeof v === "string" ? date(Date.parse(`${v}T00:00:00`), { year: true }) : null;

const name = (o: Obj) => (o.state === "draft" ? t("Draft invoice") : o.title || t("Invoice"));

/** One invoice: what it says, what is left, and the next thing to do with it. */
export default function InvoicePanel({ id }: PanelProps) {
  const inv = useOp("objects.get", { id }, { topics: ["money", "objects", "privacy"] });
  return (
    <Panel title={!inv.error && inv.data ? name(inv.data) : t("Invoice")}>
      {inv.error ? (
        <ErrorNote error={inv.error} onRetry={() => void inv.refetch()} />
      ) : (
        <Load query={inv}>{(o) => <Invoice key={o.id} o={o} />}</Load>
      )}
    </Panel>
  );
}

function Invoice({ o }: { o: Obj }) {
  const can = useCan();
  const who = useBuyer(o);
  const cur =
    amount(o, "total")?.currency ?? (typeof o.fields.currency === "string" ? o.fields.currency : null);
  const m = (minor: number) => (cur ? money({ minor, currency: cur }) : t("Amount unavailable"));
  const lines = (Array.isArray(o.fields.lines) ? o.fields.lines : []) as Line[];
  const issue = useAction("money.invoice_issue");
  const render = useAction("money.render", {
    onSuccess: (h) => {
      const url = URL.createObjectURL(new Blob([h.html], { type: "text/html" }));
      Object.assign(document.createElement("a"), { href: url, download: h.filename }).click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    },
  });
  const [paying, setPaying] = useState(false);
  const [crediting, setCrediting] = useState(false);
  const balance = amount(o, "balance");
  const open = o.state === "issued" || o.state === "part_paid";
  const total = amount(o, "total");
  const taxable = amount(o, "taxable");
  const tax = amount(o, "tax");
  const credited = amount(o, "credited");
  const paid = amount(o, "paid");
  const refunded = amount(o, "refunded");
  // A credit note can only take back what has not been credited yet.
  const canCredit =
    ["issued", "part_paid", "paid"].includes(o.state ?? "") &&
    total !== null &&
    total.minor > (credited?.minor ?? 0);
  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-center gap-3">
        {o.state && <StateLabel state={o.state} words={WORDS} />}
        <span className="nums text-xl font-semibold">{total ? money(total) : "–"}</span>
      </div>
      <Facts
        rows={[
          [t("Customer"), who],
          [t("Amount settled"), paid && (open || o.state === "paid") ? money(paid) : null],
          [t("Paid back"), refunded?.minor ? money(refunded) : null],
          [t("Credited"), credited?.minor ? money(credited) : null],
          [
            t("Left to pay"),
            balance && (open || o.state === "paid") && balance.minor >= 0 ? (
              <strong key="balance">{money(balance)}</strong>
            ) : null,
          ],
          [t("Due"), day(o.fields.due_date)],
        ]}
      />
      <div className="flex flex-wrap gap-2">
        {o.state === "draft" && (
          <Button
            kind="primary"
            busy={issue.isPending}
            why={!can("money.invoice_issue") && t("Only people who manage money can do this")}
            onClick={async () => {
              const yes = await confirm({
                title: t("Issue this invoice?"),
                about: t(
                  "It gets its number and its figures are locked. To change it later you issue a credit note.",
                ),
                action: t("Issue"),
              });
              // The draft as it is on this screen, and no later one.
              if (yes) issue.mutate({ id: o.id, version: o.version });
            }}
          >
            {t("Issue")}
          </Button>
        )}
        {open && (
          <Button
            kind="primary"
            why={
              !balance
                ? t("Amount unavailable")
                : !can("money.payment_record") && t("Only people who manage money can do this")
            }
            onClick={() => setPaying(true)}
          >
            {t("Record a payment")}
          </Button>
        )}
        {canCredit && (
          <Button
            why={!can("money.credit_note_issue") && t("Only people who manage money can do this")}
            onClick={() => setCrediting(true)}
          >
            {t("Issue a credit note")}
          </Button>
        )}
        {o.state !== "draft" && o.state !== "void" && <PaperFile id={o.id} />}
        <Button busy={render.isPending} onClick={() => render.mutate({ id: o.id })}>
          {t("Download")}
        </Button>
      </div>
      <SaleTrail record={o} />
      {o.state === "draft" && <PaperCheck id={o.id} />}
      <Facts
        rows={[
          [t("Issued"), day(o.fields.issue_date)],
          [t("Amount before tax"), taxable && money(taxable)],
          [t("Tax"), tax?.minor ? money(tax) : null],
          [t("Why it was cancelled"), o.fields.void_reason as string | undefined],
        ]}
      />
      {paid?.minor && can("objects.query") ? <Receipts invoice={o.id} currency={paid.currency} /> : null}
      {lines.length > 0 && (
        <section aria-label={t("Lines")}>
          <ul className="divide-y divide-line border-y border-line">
            {lines.map((l, i) => (
              <li key={i} className="flex items-baseline justify-between gap-4 py-2">
                <span className="min-w-0 text-pretty [overflow-wrap:anywhere]">
                  {l.description}
                  <span className="nums block text-sm text-mute">
                    {l.qty} × {m(l.unit_minor)}
                  </span>
                </span>
                <span className="nums shrink-0">{m(l.total)}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {crediting && can("money.credit_note_issue") && total && (
        <Credit invoice={o.id} total={total} close={() => setCrediting(false)} />
      )}
      {paying && can("money.payment_record") && open && balance && (
        <Pay invoice={o.id} left={balance} close={() => setPaying(false)} />
      )}
    </div>
  );
}

function Receipts({ invoice, currency }: { invoice: string; currency: string }) {
  const q = useOp(
    "objects.query",
    {
      type: "payment",
      where: [
        { field: "invoices", op: "eq", value: invoice },
        { field: "state", op: "eq", value: "cleared" },
      ],
      sort: [{ field: "received_on", dir: "desc" }],
      limit: 500,
    },
    { topics: ["money", "objects", "privacy"] },
  );
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  return (
    <Load query={q} rows={1}>
      {({ rows, total }) => (
        <section aria-label={t("Cleared payments")}>
          <h3 className="mb-1 font-medium">{t("Cleared payments")}</h3>
          {rows?.map((r) => {
            const parts = Array.isArray(r.fields.allocations) ? r.fields.allocations : [];
            const allocated = parts.find((a) => a.invoice === invoice);
            if (!allocated) return null;
            const method = r.fields.method === "upi" ? t("UPI") : t("Payment");
            return (
              <button
                key={r.id}
                type="button"
                onClick={() => openPanel("doc", r.id)}
                className="nums flex w-full flex-wrap items-baseline justify-between gap-x-3 border-t border-line py-2 text-left wrap-anywhere hover:bg-hover"
              >
                <span>
                  {method} · {day(r.fields.received_on)}
                  {typeof r.fields.reference === "string" && (
                    <span className="block text-sm text-mute">{r.fields.reference}</span>
                  )}
                  {amount(r, "tds")?.minor ? (
                    <span className="block text-sm text-fg2">
                      {t("Includes tax deducted by the customer")}
                    </span>
                  ) : null}
                </span>
                <span className="font-medium">{money({ minor: allocated.minor, currency })}</span>
              </button>
            );
          })}
          {total > (rows?.length ?? 0) && (
            <p>{t("Showing {n} of {total}", { n: rows?.length ?? 0, total })}</p>
          )}
        </section>
      )}
    </Load>
  );
}

function Pay({ invoice, left, close }: { invoice: string; left: Money; close: () => void }) {
  const [value, setValue] = useState<Money | null>(left);
  const [reference, setReference] = useState("");
  const [confirmed, setConfirmed] = useState(false);
  const pay = useAction("money.payment_record", { quiet: true, onSuccess: close });
  const data = pay.error?.data as
    | {
        code?: string;
        review?: string;
        matches?: { payment: string; received_on: string }[];
      }
    | undefined;
  const review = data?.code === "PAYMENT_DUPLICATE" ? data.review : undefined;
  function resetReview() {
    setConfirmed(false);
    pay.reset();
  }
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Record a payment")}
      about={t("{left} is left to pay.", { left: money(left) })}
      width="sm"
      actions={
        <>
          <Button kind="plain" onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={pay.isPending}
            why={
              !value || value.minor <= 0
                ? t("Type an amount first")
                : value.minor > left.minor
                  ? t("Enter no more than the amount left to pay.")
                  : review && !confirmed && t("Confirm the separate payment first")
            }
            onClick={() => {
              if (!value || value.minor <= 0 || value.minor > left.minor || (review && !confirmed)) return;
              setConfirmed(false);
              pay.mutate({
                invoice,
                amount_minor: value.minor,
                currency: value.currency,
                reference: reference.trim() || undefined,
                reviewed_duplicate: review,
              });
            }}
          >
            {review ? t("Record another payment") : t("Record payment")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <p className="text-sm text-fg2">{t("This only records money you have already received.")}</p>
        <Field
          label={t("Amount received")}
          error={
            value && value.minor > left.minor ? t("Enter no more than the amount left to pay.") : undefined
          }
        >
          <MoneyInput
            value={value}
            disabled={pay.isPending}
            onChange={(amount) => {
              resetReview();
              setValue(amount);
            }}
            currency={left.currency}
            autoFocus
          />
        </Field>
        <Field label={t("Payment reference")} optional>
          <Input
            value={reference}
            disabled={pay.isPending}
            onChange={(e) => {
              resetReview();
              setReference(e.target.value);
            }}
          />
        </Field>
        {pay.error && <ErrorNote error={pay.error} />}
        {review && value && (
          <>
            <ul className="text-sm text-fg2 wrap-anywhere">
              {data?.matches?.map((match) => (
                <li key={match.payment}>
                  {day(match.received_on)} · {money(value)} · {reference.trim()}
                </li>
              ))}
            </ul>
            <Checkbox
              checked={confirmed}
              onChange={setConfirmed}
              label={t("I verified that this is a separate payment")}
            />
          </>
        )}
      </div>
    </Dialog>
  );
}

/** A credit note takes back some or all of an issued invoice. It gets its own number and cannot be undone. */
function Credit({ invoice, total, close }: { invoice: string; total: Money; close: () => void }) {
  const [reason, setReason] = useState("");
  const [part, setPart] = useState<Money | null>(null);
  const credit = useAction("money.credit_note_issue", { quiet: true, onSuccess: close });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Issue a credit note")}
      about={t("It takes money back off this invoice. It gets its own number and cannot be undone.")}
      width="sm"
      actions={
        <>
          <Button kind="plain" onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={credit.isPending}
            why={!reason.trim() && t("Say why first")}
            onClick={() =>
              credit.mutate({ invoice, reason: reason.trim(), taxable_minor: part ? part.minor : null })
            }
          >
            {t("Issue credit note")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label={t("Why")} error={credit.error?.message}>
          <Input autoFocus value={reason} onChange={(e) => setReason(e.target.value)} />
        </Field>
        <Field label={t("Amount before tax")} optional hint={t("Leave empty to take back everything left.")}>
          <MoneyInput value={part} onChange={setPart} currency={total.currency} />
        </Field>
      </div>
    </Dialog>
  );
}
