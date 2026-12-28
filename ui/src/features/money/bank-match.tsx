import { useState } from "react";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Empty, ErrorNote, Field, Load, Select, date, money } from "@/kit";
import { useMay } from "@/shell/role";
import type { BankReview, ReceiptMatch, BankLine as StatementLine } from "@/contracts";
import { CATEGORIES } from "./expense-dialog";

const day = (v: string) => {
  const ms = Date.parse(`${v}T00:00:00`);
  return Number.isFinite(ms) ? date(ms) : t("Date unavailable");
};

export function statementSource(line: StatementLine) {
  return line.source === "owner_csv" ? t("Owner-supplied CSV") : t("Imported CSV");
}

type Choice = {
  review: BankReview;
  target: { receipt: ReceiptMatch } | { invoice: BankReview["invoices"][number] };
};

export function BankMatch({ line, close }: { line: StatementLine; close: () => void }) {
  const incoming = line.amount_minor > 0;
  const review = useOp("money.bank_review", { line: line.id }, { enabled: incoming });
  const record = useAction("money.bank_confirm", { quiet: true, onSuccess: close });
  const link = useAction("money.bank_link", { quiet: true, onSuccess: close });
  const setAside = useAction("money.bank_ignore", { quiet: true, onSuccess: close });
  const canRecord = useMay("money.bank_confirm");
  const canLink = useMay("money.bank_link");
  const canIgnore = useMay("money.bank_ignore");
  const [category, setCategory] = useState("other");
  const [choice, setChoice] = useState<Choice>();
  const sameDayReceipts = choice?.review.receipts.filter((receipt) => receipt.date_matches) ?? [];
  const current = choice?.review.line ?? review.data?.line ?? line;
  const amount = money({ minor: current.amount_minor, currency: current.currency });
  const busy = record.isPending || link.isPending || setAside.isPending;
  const error = record.error ?? link.error ?? setAside.error;
  const changed = Boolean(choice && (review.error || review.data?.proof !== choice.review.proof));
  const refresh = () => {
    setChoice(undefined);
    record.reset();
    link.reset();
    setAside.reset();
    void review.refetch();
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={incoming ? t("Review a statement line") : t("Record this as a cost")}
      about={`${day(current.on_date)} · ${current.description} · ${amount}`}
      width="md"
      actions={
        <>
          {canIgnore && !choice && (
            <Button disabled={busy} onClick={() => setAside.mutate({ line: line.id })}>
              {t("Set this line aside")}
            </Button>
          )}
          <Button onClick={close}>{t("Not now")}</Button>
        </>
      }
    >
      <p className="mb-3 text-sm text-mute">
        {statementSource(current)}
        {current.reference && (
          <>
            {" "}
            · {t("Reference")}: {current.reference}
          </>
        )}
      </p>
      {incoming ? (
        choice ? (
          <div className="flex flex-col gap-3">
            {"receipt" in choice.target ? (
              <>
                <ReceiptDetails receipt={choice.target.receipt} line={current} />
                <p>
                  {t(
                    "Link this receipt only if it is for the same transfer. The invoice balance stays the same.",
                  )}
                </p>
                {canLink && (
                  <Button
                    kind="primary"
                    className="self-start"
                    disabled={busy || changed || Boolean(error)}
                    onClick={() => {
                      if (!("receipt" in choice.target)) return;
                      link.mutate({
                        line: line.id,
                        receipt: choice.target.receipt.choice,
                        review: choice.review.proof,
                      });
                    }}
                  >
                    {t("Link existing receipt")}
                  </Button>
                )}
              </>
            ) : (
              <>
                <InvoiceDetails invoice={choice.target.invoice} line={current} />
                {sameDayReceipts.length > 0 && (
                  <ul className="divide-y divide-line border-y border-line">
                    {sameDayReceipts.map((receipt) => (
                      <li key={receipt.payment} className="py-2">
                        <ReceiptDetails receipt={receipt} line={current} />
                      </li>
                    ))}
                  </ul>
                )}
                <p>{t("Record {amount} as a new payment on this invoice.", { amount })}</p>
                {canRecord && (
                  <Button
                    kind="primary"
                    className="self-start"
                    disabled={busy || changed || Boolean(error)}
                    onClick={() => {
                      if (!("invoice" in choice.target)) return;
                      record.mutate({
                        line: line.id,
                        invoice: choice.target.invoice.invoice,
                        review: choice.review.proof,
                      });
                    }}
                  >
                    {t("Record new payment")}
                  </Button>
                )}
              </>
            )}
            {!changed && !error && (
              <Button className="self-start" disabled={busy} onClick={() => setChoice(undefined)}>
                {t("Back to matches")}
              </Button>
            )}
          </div>
        ) : (
          <Load query={review}>
            {(data) => (
              <BankMatchOptions
                review={data}
                canLink={canLink && !busy}
                canRecord={canRecord && !busy}
                choose={(target) => setChoice({ review: data, target })}
              />
            )}
          </Load>
        )
      ) : (
        <div className="flex flex-col gap-3">
          <Field label={t("Kind of cost")}>
            <Select value={category} onChange={setCategory} options={CATEGORIES()} />
          </Field>
          {canRecord && (
            <Button
              kind="primary"
              className="self-start"
              disabled={busy}
              onClick={() => record.mutate({ line: line.id, category })}
            >
              {t("Record the cost")}
            </Button>
          )}
        </div>
      )}
      {error && <ErrorNote error={error} className="mt-3" />}
      {changed && !error && <p role="status">{t("The matches changed while you were reviewing.")}</p>}
      {incoming && (changed || error || review.error) && (
        <Button className="mt-3" disabled={busy} onClick={refresh}>
          {t("Review current matches")}
        </Button>
      )}
    </Dialog>
  );
}

export function BankMatchOptions({
  review,
  canLink,
  canRecord,
  choose,
}: {
  review: BankReview;
  canLink: boolean;
  canRecord: boolean;
  choose: (target: Choice["target"]) => void;
}) {
  if (review.invoices.length === 0 && review.receipts.length === 0) {
    return (
      <Empty title={t("No invoice looks like this")}>
        {t("Set this line aside if you cannot identify the transfer.")}
      </Empty>
    );
  }
  return (
    <div className="flex flex-col gap-3">
      {review.receipts.length > 0 && (
        <div>
          <p className="mb-2">
            {t("There may already be a receipt for this transfer. Compare it with the statement line.")}
          </p>
          <ul className="divide-y divide-line border-y border-line">
            {review.receipts.map((receipt) => (
              <li key={receipt.payment} className="flex flex-wrap items-start justify-between gap-2 py-2">
                <ReceiptDetails receipt={receipt} line={review.line} />
                {receipt.status === "can_link" && canLink && (
                  <Button size="sm" onClick={() => choose({ receipt })}>
                    {t("Review receipt")}
                  </Button>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
      {review.invoices.length > 0 && (
        <ul className="divide-y divide-line border-y border-line">
          {review.invoices.map((invoice) => (
            <li key={invoice.invoice} className="flex items-start justify-between gap-3 py-2">
              <InvoiceDetails invoice={invoice} line={review.line} />
              {canRecord && (
                <Button size="sm" onClick={() => choose({ invoice })}>
                  {t("Review new payment")}
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function ReceiptDetails({ receipt, line }: { receipt: ReceiptMatch; line: StatementLine }) {
  const labels = {
    can_link: receipt.reference_matches
      ? t("Matching transfer reference")
      : receipt.date_matches
        ? t("Same amount and date")
        : t("Same amount, different receipt date"),
    already_linked: t("Already linked to a statement line"),
    not_cleared: t("Receipt is unavailable for linking"),
  };
  return (
    <div className="min-w-0">
      <p>
        {money({ minor: line.amount_minor, currency: line.currency })} · {day(receipt.received_on)}
      </p>
      {receipt.buyer_title && <p>{receipt.buyer_title}</p>}
      {receipt.invoices.map((invoice) => (
        <p key={invoice.id} className="text-sm text-mute">
          {[
            invoice.number ?? t("An invoice"),
            invoice.buyer_title,
            money({ minor: invoice.minor, currency: line.currency }),
          ]
            .filter(Boolean)
            .join(" · ")}
        </p>
      ))}
      <p className="break-all text-sm text-mute">
        {t("Receipt {id}", { id: receipt.payment })} · {labels[receipt.status]}
      </p>
      {receipt.reference_differs && (
        <p className="text-sm text-mute">
          {t("The recorded reference differs from the statement reference.")}
        </p>
      )}
    </div>
  );
}

function InvoiceDetails({ invoice, line }: { invoice: BankReview["invoices"][number]; line: StatementLine }) {
  const reasons = invoice.reasons.map((reason) => {
    switch (reason) {
      case "The amount is exactly what is left to pay.":
        return t("The amount is exactly what is left to pay.");
      case "The amount is the invoice total.":
        return t("The amount is the invoice total.");
      case "Could be a part payment.":
        return t("Could be a part payment.");
      default: {
        const mention = [invoice.number, invoice.buyer_title].find(
          (name) => name && reason === `The description mentions ${name}.`,
        );
        return mention ? t("The description mentions {name}.", { name: mention }) : reason;
      }
    }
  });
  return (
    <span className="min-w-0">
      {[invoice.number ?? t("An invoice"), invoice.buyer_title].filter(Boolean).join(" · ")}
      <span className="block text-sm text-mute">
        {t("Left to pay {left}", { left: money({ minor: invoice.balance_minor, currency: line.currency }) })}
        {reasons.length > 0 && <> · {reasons.join(" ")}</>}
      </span>
    </span>
  );
}
