/** Writing an invoice, an offer, an order or a repeating bill: who it is for, what is sold, and when. */
import { type FormEvent, useState } from "react";
import type { Object as Obj } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select } from "@/kit";
import { openPanel } from "@/shell/panel";
import {
  CustomerPick,
  LinesEditor,
  type Row,
  emptyRow,
  localDay,
  rowsReady,
  toLines,
  useCurrency,
} from "./parts";

export type Kind = "invoice" | "offer" | "order" | "plan";

const TITLES: Record<Kind, () => string> = {
  invoice: () => t("Write an invoice"),
  offer: () => t("Write an offer"),
  order: () => t("Record an order"),
  plan: () => t("Set up a repeating bill"),
};
const ABOUT: Record<Kind, () => string> = {
  invoice: () => t("It is a draft until you issue it. Nothing is sent to the customer."),
  offer: () => t("A priced proposal. It is not sent from here: mark it sent when you have sent it."),
  order: () => t("Work the customer has agreed to. You can invoice it whole or in parts."),
  plan: () => t("A draft invoice is raised each time. You issue it yourself."),
};
const GO: Record<Kind, () => string> = {
  invoice: () => t("Save draft"),
  offer: () => t("Save offer"),
  order: () => t("Save order"),
  plan: () => t("Start plan"),
};

const today = () => localDay();

export function NewDocument({ kind, close }: { kind: Kind; close: () => void }) {
  const currency = useCurrency();
  const [customer, setCustomer] = useState<string | null>(null);
  const [rows, setRows] = useState<Row[]>([emptyRow()]);
  const [until, setUntil] = useState("");
  const [due, setDue] = useState("");
  const [title, setTitle] = useState("");
  const [every, setEvery] = useState<"month" | "quarter" | "year">("month");
  const [starts, setStarts] = useState(today());
  const done = (o: Obj) => {
    close();
    openPanel(kind === "invoice" ? "invoice" : "doc", o.id);
  };
  const invoice = useAction("money.invoice_create", { quiet: true, onSuccess: done });
  const offer = useAction("money.offer_save", { quiet: true, onSuccess: done });
  const order = useAction("money.order_create", { quiet: true, onSuccess: done });
  const plan = useAction("money.recurring_save", { quiet: true, onSuccess: done });
  const run = { invoice, offer, order, plan }[kind];
  const missing =
    (!customer && t("Choose a customer first")) ||
    (!rowsReady(rows) && t("Fill in every line: what, how many and the price")) ||
    (kind === "plan" && !title.trim() && t("Give the plan a name first")) ||
    false;
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (missing || !customer) return;
    const lines = toLines(rows);
    if (kind === "invoice") invoice.mutate({ customer, lines, due_days: due ? Number(due) : null, currency });
    if (kind === "offer") offer.mutate({ customer, lines, valid_until: until || null, currency });
    if (kind === "order") order.mutate({ customer, lines, currency });
    if (kind === "plan")
      plan.mutate({ customer, lines, title: title.trim(), every, starts_on: starts, currency });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={TITLES[kind]()}
      about={ABOUT[kind]()}
      width="lg"
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="new-document" busy={run.isPending} why={missing}>
            {GO[kind]()}
          </Button>
        </>
      }
    >
      <form id="new-document" onSubmit={submit} className="flex flex-col gap-4">
        <Field label={t("Customer")}>
          <CustomerPick value={customer} onChange={setCustomer} />
        </Field>
        {kind === "plan" && (
          <Field label={t("Name of the plan")}>
            <Input value={title} onChange={(e) => setTitle(e.target.value)} />
          </Field>
        )}
        <LinesEditor rows={rows} onChange={setRows} currency={currency} />
        {kind === "offer" && (
          <Field label={t("Good until")} optional>
            <Input type="date" value={until} onChange={(e) => setUntil(e.target.value)} />
          </Field>
        )}
        {kind === "invoice" && (
          <Field label={t("Days to pay")} optional hint={t("Left empty, the workspace's usual terms apply.")}>
            <Input
              inputMode="numeric"
              className="nums"
              value={due}
              onChange={(e) => setDue(e.target.value)}
            />
          </Field>
        )}
        {kind === "plan" && (
          <div className="grid grid-cols-2 gap-3">
            <Field label={t("How often")}>
              <Select
                value={every}
                onChange={setEvery}
                options={[
                  { value: "month", label: t("Every month") },
                  { value: "quarter", label: t("Every three months") },
                  { value: "year", label: t("Every year") },
                ]}
              />
            </Field>
            <Field label={t("First one on")}>
              <Input type="date" value={starts} onChange={(e) => setStarts(e.target.value)} />
            </Field>
          </div>
        )}
        {run.error && <ErrorNote error={run.error} />}
      </form>
    </Dialog>
  );
}
