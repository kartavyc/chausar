import { useState } from "react";
import type { Generation, GenerationSpend, Money, Receipt } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Input, Load, minorDigits, money, parseMoney } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { ApprovalChoices, approvalSummary } from "./media-approval";
import { openOrders, OrderLimits } from "./order-limits";

function exact(value: Money) {
  return money(value, { exact: true }) + " " + value.currency;
}

// Match content.spend. A failed job can still be billed. Only a withdrawal
// or a rejection tied to this exact order takes it out of pending costs.
export function inactiveOrder(g: Generation, receipt?: Receipt) {
  if (g.charge || !g.quote.paid || g.provider_job_id != null) return false;
  if (g.state === "cancelled") return g.receipt_id == null;
  return (
    g.state === "failed" &&
    !!g.receipt_id &&
    receipt?.id === g.receipt_id &&
    receipt.tool === "content.generate" &&
    receipt.key === "content-gen:" + g.id &&
    receipt.state === "failed"
  );
}

export function GenerationPrice({ g, inactive = inactiveOrder(g) }: { g: Generation; inactive?: boolean }) {
  if (inactive) return <span>{t("No charge recorded. This order is no longer pending.")}</span>;
  if (!g.quote.paid && !g.charge) return <span>{t("Free")}</span>;
  return (
    <span className="nums flex flex-col gap-0.5 text-sm">
      {g.charge && (
        <span className="font-medium text-fg">
          {g.charge.source === "provider"
            ? t("Charged {amount}", { amount: exact(g.charge.amount) })
            : t("Recorded {amount}", { amount: exact(g.charge.amount) })}
        </span>
      )}
      {!g.charge && <span>{t("No charge recorded.")}</span>}
      {g.quote.paid && (
        <span className="text-fg2">
          {g.quote.amount ? t("Estimated {amount}", { amount: exact(g.quote.amount) }) : t("No estimate")}
        </span>
      )}
    </span>
  );
}

export function ReceiptPrice({ receipt, id }: { receipt: Receipt; id: string }) {
  const workspace = useWorkspace();
  const match =
    receipt.workspace_id === workspace.id &&
    receipt.tool === "content.generate" &&
    receipt.key === "content-gen:" + id;
  const item = useOp(
    "content.generation_get",
    { id },
    { enabled: match, topics: ["content", "content_generations"] },
  );
  const g = item.data;
  return match && !item.error && g?.id === id && g.receipt_id === receipt.id ? (
    <GenerationPrice g={g} inactive={inactiveOrder(g, receipt)} />
  ) : null;
}

// Older engines support the output cap alone.
function review(report: GenerationSpend) {
  if (
    "always_ask" in report &&
    typeof report.always_ask === "boolean" &&
    "revision" in report &&
    typeof report.revision === "string" &&
    report.revision
  ) {
    return { always_ask: report.always_ask, revision: report.revision };
  }
}

export function Spend() {
  const data = useOp("content.spend", {}, { topics: ["content", "content_generations", "policies"] });
  const owner = useOwner();
  const [edit, setEdit] = useState<GenerationSpend>();
  const current = data.data && review(data.data);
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
                <Button size="sm" disabled={!!data.error} onClick={() => setEdit(report)}>
                  {t("Edit limit")}
                </Button>
              )}
            </div>
          </div>
          <div className="mt-3 border-t border-line pt-2">
            <OrderLimits report={report} />
          </div>
          <p className="mt-1 text-sm text-fg2">
            {t("Each provider charges its connected account directly.")}{" "}
            {current && approvalSummary(current.always_ask, report.ask_kinds)}
          </p>
          <p className="mt-1 text-sm text-mute">
            {t("Estimates exclude recorded charges. Pending jobs may still cost money.")}{" "}
            {report.unpriced > 0 && t("No price yet · {count}", { count: report.unpriced })}{" "}
            {report.outstanding > 0 && t("Pending or interrupted · {count}", { count: report.outstanding })}
          </p>
          {report.outstanding > 0 && <Pending report={report} />}
          {owner && edit && (
            <MediaLimitEditor
              original={edit}
              stale={
                !!data.error || edit.limit !== report.limit || review(edit)?.revision !== current?.revision
              }
              close={() => {
                setEdit(undefined);
                void data.refetch();
              }}
            />
          )}
        </section>
      )}
    </Load>
  );
}

function Pending({ report }: { report: GenerationSpend }) {
  const orders = openOrders(report);
  if (!orders) return null;
  return (
    <div className="nums mt-1 text-sm text-fg2 wrap-anywhere">
      {orders.pending_estimates.map((m) => (
        <p key={m.currency}>{t("Pending estimate · {amount}", { amount: exact(m) })}</p>
      ))}
      {orders.pending_unpriced > 0 && (
        <p>{t("Pending without an estimate · {count}", { count: orders.pending_unpriced })}</p>
      )}
    </div>
  );
}

export function MediaLimitEditor({
  original,
  stale,
  close,
}: {
  original: GenerationSpend;
  stale: boolean;
  close: () => void;
}) {
  const previous = review(original);
  const orders = previous && openOrders(original);
  const [enabled, enable] = useState(orders?.open_limit != null);
  const [open, setOpen] = useState(String(orders?.open_limit ?? ""));
  const [units, set] = useState(String(original.limit));
  const [ask, setAsk] = useState(previous?.always_ask ?? false);
  const [selected, setSelected] = useState(original.ask_kinds);
  const save = useAction("content.paid_limit", { onSuccess: close });
  const changed = stale || save.error?.code === "conflict";
  const valid =
    /^\d{1,3}$/.test(units) &&
    Number(units) <= 100 &&
    (!enabled || (/^\d+$/.test(open) && Number(open) <= 0xffff_ffff));
  const update = {
    units: Number(units),
    ...(previous && { always_ask: ask, revision: previous.revision }),
    ...(previous && selected && { ask_kinds: selected }),
    ...(orders && { open_limit: enabled ? { units: Number(open) } : ("off" as const) }),
  };
  return (
    <Dialog
      open
      title={t("Limit paid generations")}
      onOpenChange={(open) => !open && close()}
      actions={
        <Button
          kind="primary"
          disabled={!valid || changed}
          busy={save.isPending}
          onClick={() => save.mutate(update)}
        >
          {t("Save limit")}
        </Button>
      }
    >
      <p className="mb-4 text-sm text-fg2">
        {t(
          "Each agent or workflow run has its own limit. Four pictures count as four. Interrupted orders still count. Direct orders do not use this allowance.",
        )}
      </p>
      <Field
        label={t("Paid pictures and videos per run")}
        hint={t(
          "Choose 0 to block automated orders or a number up to 100. Approval cannot raise this limit.",
        )}
      >
        <Input
          disabled={changed || save.isPending}
          inputMode="numeric"
          maxLength={3}
          value={units}
          onChange={(e) => set(e.target.value)}
        />
      </Field>
      {orders && (
        <div className="mt-4 space-y-2 border-t border-line pt-4">
          <Checkbox
            checked={enabled}
            onChange={enable}
            disabled={changed || save.isPending}
            label={t("Limit open paid pictures and videos across this workspace")}
          />
          <p className="text-sm text-fg2">
            {t(
              "This includes your direct orders and all runs. Paused jobs still count. For uncertain orders, check the bill and record the charge.",
            )}
          </p>
          {enabled && (
            <Field
              label={t("Maximum open pictures and videos")}
              hint={t(
                "Zero blocks new orders and stops queued ones. Orders already sent may still finish and cost money.",
              )}
            >
              <Input
                disabled={changed || save.isPending}
                inputMode="numeric"
                value={open}
                onChange={(e) => setOpen(e.target.value)}
              />
            </Field>
          )}
        </div>
      )}
      {previous && (
        <ApprovalChoices
          all={ask}
          setAll={setAsk}
          selected={selected}
          setSelected={setSelected}
          disabled={changed || save.isPending}
        />
      )}
      {changed && (
        <p role="alert" className="mt-3 text-sm">
          {t("Close and reopen this window to check the latest settings.")}
        </p>
      )}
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
