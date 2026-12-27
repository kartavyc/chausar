import { useState } from "react";
import type { Generation, Money } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Load, minorDigits, money, parseMoney } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";

function exact(value: Money) {
  return money(value, { exact: true }) + " " + value.currency;
}

export function GenerationPrice({ g }: { g: Generation }) {
  if (!g.quote.paid) return <span>{t("Free")}</span>;
  return (
    <span className="nums flex flex-col gap-0.5 text-sm">
      {g.charge && (
        <span className="font-medium text-fg">
          {g.charge.source === "provider"
            ? t("Charged {amount}", { amount: exact(g.charge.amount) })
            : t("Recorded {amount}", { amount: exact(g.charge.amount) })}
        </span>
      )}
      <span className="text-fg2">
        {g.quote.amount ? t("Estimated {amount}", { amount: exact(g.quote.amount) }) : t("No estimate")}
      </span>
    </span>
  );
}

export function ReceiptPrice({ receipt, id }: { receipt: string; id: string }) {
  const item = useOp("content.generation_get", { id }, { topics: ["content", "content_generations"] });
  return item.data?.receipt_id === receipt ? <GenerationPrice g={item.data} /> : null;
}

export function Spend() {
  const data = useOp("content.spend", {}, { topics: ["content", "content_generations"] });
  const owner = useOwner();
  const [edit, setEdit] = useState(false);
  return (
    <Load query={data} rows={1}>
      {(report) => (
        <section className="mb-5 rounded-xl border border-line px-4 py-3" aria-label={t("Generation costs")}>
          <div className="flex flex-wrap gap-x-7 gap-y-3">
            <div className="min-w-36 flex-1">
              <h3 className="text-sm font-medium text-fg2">{t("Confirmed costs")}</h3>
              <p className="nums mt-1 text-lg font-semibold wrap-anywhere">
                {report.actual.length
                  ? report.actual.map((m) => (
                      <span key={m.currency} className="block">
                        {exact(m)}
                      </span>
                    ))
                  : t("None recorded")}
              </p>
            </div>
            <div className="min-w-36 flex-1">
              <h3 className="text-sm font-medium text-fg2">{t("Estimates for finished work")}</h3>
              <p className="nums mt-1 text-lg font-semibold wrap-anywhere">
                {report.estimates.length
                  ? report.estimates.map((m) => (
                      <span key={m.currency} className="block">
                        {exact(m)}
                      </span>
                    ))
                  : t("None")}
              </p>
            </div>
            <div className="flex min-w-40 flex-1 items-center justify-between gap-2">
              <div>
                <h3 className="text-sm font-medium text-fg2">{t("Per automated run")}</h3>
                <p className="mt-1 font-semibold">
                  {t("Images and videos · {limit}", { limit: report.limit })}
                </p>
              </div>
              {owner && (
                <Button size="sm" onClick={() => setEdit(true)}>
                  {t("Edit limit")}
                </Button>
              )}
            </div>
          </div>
          <p className="mt-3 border-t border-line pt-2 text-sm text-mute">
            {t("Estimates cover finished work without a recorded charge. Pending jobs may still cost money.")}{" "}
            {report.unpriced > 0 && t("No price yet · {count}", { count: report.unpriced })}{" "}
            {report.outstanding > 0 && t("Pending or interrupted · {count}", { count: report.outstanding })}
          </p>
          {edit && <Limit value={report.limit} close={() => setEdit(false)} />}
        </section>
      )}
    </Load>
  );
}

function Limit({ value, close }: { value: number; close: () => void }) {
  const [units, set] = useState(String(value));
  const save = useAction("content.paid_limit", { onSuccess: close });
  const valid = /^\d{1,3}$/.test(units) && Number(units) <= 100;
  return (
    <Dialog
      open
      title={t("Limit paid generations")}
      onOpenChange={(open) => !open && close()}
      actions={
        <Button
          kind="primary"
          disabled={!valid}
          busy={save.isPending}
          onClick={() => save.mutate({ units: Number(units) })}
        >
          {t("Save limit")}
        </Button>
      }
    >
      <p className="mb-4 text-sm text-fg2">
        {t(
          "This applies to each agent or workflow run. A request for four pictures counts as four. Interrupted requests still count. Work you start yourself is unaffected.",
        )}
      </p>
      <Field
        label={t("Paid pictures and videos per run")}
        hint={t("Choose 0 to block automated requests, or a number up to 100.")}
      >
        <Input inputMode="numeric" maxLength={3} value={units} onChange={(e) => set(e.target.value)} />
      </Field>
    </Dialog>
  );
}

export function PriceActions({ g }: { g: Generation }) {
  const can = useCan();
  const owner = useOwner();
  const [editing, set] = useState(false);
  const finished = !["queued", "submitted", "dispatching", "stopping"].includes(g.state);
  return (
    <>
      {g.receipt_id && can("receipts.get") && (
        <Button size="sm" kind="ghost" onClick={() => openPanel("receipt", g.receipt_id!)}>
          {t("Receipt")}
        </Button>
      )}
      {finished && owner && g.quote.paid && g.charge?.source !== "provider" && (
        <Button size="sm" onClick={() => set(true)}>
          {g.charge ? t("Edit charge") : t("Record charge")}
        </Button>
      )}
      {editing && <Charge g={g} close={() => set(false)} />}
    </>
  );
}

function Charge({ g, close }: { g: Generation; close: () => void }) {
  // Keep the original amount as the precondition even when a different device changes it.
  const [previous] = useState(g.charge?.amount);
  const [currency, setCurrency] = useState(previous?.currency ?? g.quote.amount?.currency ?? "USD");
  const [amount, setAmount] = useState(
    previous ? String(previous.minor / 10 ** minorDigits(previous.currency)) : "",
  );
  const valid = /^[A-Z]{3}$/.test(currency) && /^\d+(\.\d+)?$/.test(amount) && parseMoney(amount, currency);
  const save = useAction("content.record_charge", { onSuccess: close });
  return (
    <Dialog
      open
      title={t("Amount on the provider bill")}
      onOpenChange={(open) => !open && close()}
      actions={
        <Button
          kind="primary"
          busy={save.isPending}
          disabled={!valid}
          onClick={() => save.mutate({ id: g.id, previous, currency, amount })}
        >
          {t("Save charge")}
        </Button>
      }
    >
      <div className="space-y-3">
        <div className="text-sm text-fg2 wrap-anywhere">
          {g.provider} · {g.model}
          {g.provider_job_id && <> · {g.provider_job_id}</>}
        </div>
        <GenerationPrice g={g} />
        <p className="text-sm text-fg2">
          {t(
            "Enter the total for this request, including all outputs. This updates the cost report only. No payment is made.",
          )}
        </p>
        <div className="grid grid-cols-[6rem_1fr] gap-3">
          <Field label={t("Currency")}>
            <Input
              maxLength={3}
              value={currency}
              onChange={(e) => setCurrency(e.target.value.toUpperCase())}
            />
          </Field>
          <Field label={t("Amount charged")}>
            <Input inputMode="decimal" value={amount} onChange={(e) => setAmount(e.target.value)} />
          </Field>
        </div>
        {amount && !valid && (
          <p role="status" className="text-sm text-fg2">
            {t("Check the currency code and decimal places.")}
          </p>
        )}
      </div>
    </Dialog>
  );
}
