/** Writing down something that was spent. */
import { type FormEvent, useState } from "react";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, MoneyInput, Select } from "@/kit";
import type { Money } from "@/contracts";
import { openPanel } from "@/shell/panel";
import { localDay, useCurrency } from "./parts";

export const CATEGORIES = () => [
  { value: "agents", label: t("Agents and AI") },
  { value: "tools", label: t("Software and tools") },
  { value: "contractors", label: t("People you pay for work") },
  { value: "marketing", label: t("Marketing: winning customers") },
  { value: "travel", label: t("Travel") },
  { value: "office", label: t("Office") },
  { value: "fees", label: t("Fees and charges") },
  { value: "other", label: t("Something else") },
];

export function ExpenseDialog({ close }: { close: () => void }) {
  const currency = useCurrency();
  const [what, setWhat] = useState("");
  const [amount, setAmount] = useState<Money | null>(null);
  const [on, setOn] = useState(() => localDay());
  const [category, setCategory] = useState<string>("other");
  const [vendor, setVendor] = useState("");
  const add = useAction("money.expense_record", {
    quiet: true,
    onSuccess: (o) => {
      close();
      openPanel("doc", o.id);
    },
  });
  const missing = (!what.trim() && t("Say what it was for first")) || (!amount && t("Type an amount first"));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (missing || !amount) return;
    add.mutate({
      description: what.trim(),
      amount_minor: amount.minor,
      currency: amount.currency,
      spent_on: on,
      category,
      vendor: vendor.trim() || null,
    });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Record an expense")}
      about={t("Marketing is what the cost of winning a customer is worked out from.")}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="new-expense" busy={add.isPending} why={missing}>
            {t("Save expense")}
          </Button>
        </>
      }
    >
      <form id="new-expense" onSubmit={submit} className="flex flex-col gap-3">
        <Field label={t("What it was for")}>
          <Input autoFocus value={what} onChange={(e) => setWhat(e.target.value)} />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label={t("Amount")}>
            <MoneyInput value={amount} onChange={setAmount} currency={currency} />
          </Field>
          <Field label={t("Date")}>
            <Input type="date" value={on} onChange={(e) => setOn(e.target.value)} />
          </Field>
        </div>
        <Field label={t("Kind of cost")}>
          <Select value={category} onChange={setCategory} options={CATEGORIES()} />
        </Field>
        <Field label={t("Paid to")} optional>
          <Input value={vendor} onChange={(e) => setVendor(e.target.value)} />
        </Field>
        {add.error && <ErrorNote error={add.error} />}
      </form>
    </Dialog>
  );
}
