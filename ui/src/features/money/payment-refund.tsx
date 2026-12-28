import { useQueries } from "@tanstack/react-query";
import { useState } from "react";
import type { Money, Object as Obj, QueryResult } from "@/contracts";
import { opQuery, useAction, useEngine, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Load, MoneyInput, Select, confirm, money } from "@/kit";
import { useMay } from "@/shell/role";
import { amountOf } from "./parts";

type Allocation = { invoice: string; minor: number };

function useRefundTotal(payment: string, invoice: string | null = null, enabled = true) {
  return useOp(
    "objects.query",
    {
      type: "refund",
      where: [
        { field: "payment", op: "eq", value: payment },
        { field: "amount", op: "gt", value: 0 },
        ...(invoice ? [{ field: "invoice", op: "eq" as const, value: invoice }] : []),
      ],
      include_archived: true,
      measures: [{ fn: "sum", field: "amount", as: "refunded" }],
    },
    { enabled, topics: ["money", "objects"] },
  );
}

function refundedMinor(result: QueryResult, currency: string) {
  const amounts = result.groups?.[0]?.measures.refunded;
  if (!Array.isArray(amounts)) return 0;
  const amount = amounts.find((m): m is Money => m?.currency === currency && Number.isSafeInteger(m.minor));
  return amount?.minor ?? 0;
}

export function ClearedPaymentActions({ payment }: { payment: Obj }) {
  const [recording, setRecording] = useState(false);
  const mayRefund = useMay("money.refund_record");
  const mayReverse = useMay("money.payment_step");
  const reverse = useAction("money.payment_step");
  const total = useRefundTotal(payment.id);
  const received = amountOf(payment, "amount");
  if (!received) return null;
  return (
    <Load query={total} rows={1}>
      {(result) => {
        const refunded = refundedMinor(result, received.currency);
        const left = { ...received, minor: Math.max(0, received.minor - refunded) };
        return (
          <>
            <Button
              why={
                !mayRefund
                  ? t("Only people who manage money can do this")
                  : !left.minor && t("This payment has been fully refunded.")
              }
              onClick={() => setRecording(true)}
            >
              {t("Record a refund")}
            </Button>
            <Button
              busy={reverse.isPending}
              why={
                !mayReverse
                  ? t("Only people who manage money can do this")
                  : result.total > 0 && t("This payment already has a refund and cannot be reversed.")
              }
              onClick={async () => {
                if (
                  await confirm({
                    title: t("Take this payment back?"),
                    about: t(
                      "Use this when the payment was recorded by mistake. Reversing it restores the balances of any invoices it paid.",
                    ),
                    action: t("Take it back"),
                  })
                )
                  reverse.mutate({ id: payment.id, event: "reverse" });
              }}
            >
              {t("Recorded by mistake")}
            </Button>
            {refunded > 0 && (
              <span className="self-center text-sm text-mute">
                {t("{amount} refunded", { amount: money({ ...received, minor: refunded }) })}
              </span>
            )}
            {recording && mayRefund && (
              <RefundDialog payment={payment} left={left} close={() => setRecording(false)} />
            )}
          </>
        );
      }}
    </Load>
  );
}

function RefundDialog({ payment, left, close }: { payment: Obj; left: Money; close: () => void }) {
  const [amount, setAmount] = useState<Money | null>(null);
  const [chosen, choose] = useState<string | null>(null);
  const allocations = (
    Array.isArray(payment.fields.allocations) ? payment.fields.allocations : []
  ) as Allocation[];
  const split = allocations.length > 1;
  const invoice = split ? chosen : (allocations[0]?.invoice ?? null);
  const allocation = allocations.find((a) => a.invoice === invoice);
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const invoices = useQueries({
    queries: allocations.map(({ invoice }) => opQuery(engine, workspace, "objects.get", { id: invoice })),
  });
  const total = useRefundTotal(payment.id, invoice, split && !!allocation);
  const refund = useAction("money.refund_record", { quiet: true, onSuccess: close });
  const max =
    split && allocation && total.data
      ? Math.max(0, Math.min(left.minor, allocation.minor - refundedMinor(total.data, left.currency)))
      : left.minor;
  const remaining = t("Up to {amount} can still be refunded.", { amount: money({ ...left, minor: max }) });
  const valid =
    (!split || (!!allocation && !!total.data)) && !!amount && amount.minor > 0 && amount.minor <= max;
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={t("Record a refund")}
      about={t("Record money you have already returned.")}
      width="sm"
      actions={
        <Button
          kind="primary"
          busy={refund.isPending}
          disabled={!valid}
          onClick={() => {
            if (valid)
              refund.mutate({
                payment: payment.id,
                invoice: invoice ?? undefined,
                amount_minor: amount.minor,
              });
          }}
        >
          {t("Record refund")}
        </Button>
      }
    >
      <div className="flex flex-col gap-3">
        {split && (
          <Field label={t("Invoice")} error={total.error?.message}>
            <Select
              placeholder={t("Choose an invoice")}
              value={invoice}
              onChange={choose}
              options={allocations.map((a, i) => ({
                value: a.invoice,
                label: invoices[i]?.data?.title || a.invoice,
                hint: t("{amount} paid toward this invoice", { amount: money({ ...left, minor: a.minor }) }),
              }))}
            />
          </Field>
        )}
        {!split && invoice && <p>{invoices[0]?.data?.title || invoice}</p>}
        <Field
          label={t("Paid back")}
          hint={split && !total.data ? undefined : remaining}
          error={refund.error?.message ?? (amount && amount.minor > max ? remaining : undefined)}
        >
          <MoneyInput value={amount} onChange={setAmount} currency={left.currency} autoFocus={!split} />
        </Field>
      </div>
    </Dialog>
  );
}
