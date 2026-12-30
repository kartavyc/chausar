import { Plus, X } from "lucide-react";
import { useMemo } from "react";
import type { LineInput, Money, Object as Obj } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, IconButton, Input, MoneyInput, Select, Waiting, money } from "@/kit";

/** A goal can target a different currency from the workspace's invoices and expenses. */
export function useCurrency(): string {
  return useWorkspace().currency;
}

/** Customers by id, for naming whoever a document is for. */
export function useCustomers() {
  const q = useOp(
    "objects.query",
    { type: "customer", sort: [{ field: "title", dir: "asc" }], limit: 500 },
    { topics: ["privacy", "devices"] },
  );
  const data = q.error ? undefined : q.data;
  const byId = useMemo(() => new Map((data?.rows ?? []).map((r) => [r.id, r.title])), [data]);
  const rows = data?.rows ?? [];
  return { rows, byId, loading: q.isLoading, error: q.error };
}

/** The order can come from a lead, or a customer outside the directory page. */
export function useBuyer(o: Obj) {
  const { byId } = useCustomers();
  const id = typeof o.fields.customer === "string" ? o.fields.customer : "";
  const name = byId.get(id);
  const q = useOp(
    "objects.get",
    { id },
    { enabled: !!id && !name, topics: ["objects", "privacy", "devices"] },
  );
  const party = q.error ? undefined : q.data;
  return (
    name ??
    (party &&
    party.id === id &&
    party.workspace_id === o.workspace_id &&
    !party.archived &&
    !party.merged_into
      ? party.title
      : null)
  );
}

export const amountOf = (o: Obj, key: string): Money | null => {
  const v = o.fields[key];
  return v && typeof v === "object" && "minor" in v ? (v as Money) : null;
};
export const showAmount = (o: Obj, key: string) => {
  const m = amountOf(o, key);
  return m ? money(m) : "–";
};

export function CustomerPick({
  value,
  onChange,
  label,
}: {
  value: string | null;
  onChange: (id: string) => void;
  label?: string;
}) {
  const { rows, loading } = useCustomers();
  if (loading) return <Waiting rows={1} />;
  return (
    <Select
      label={label ?? t("Customer")}
      value={value}
      onChange={onChange}
      placeholder={rows.length ? t("Choose a customer") : t("Add a customer first")}
      options={rows.map((r) => ({ value: r.id, label: r.title }))}
    />
  );
}

/** What a person types for one line; turned into the engine's line on the way out. */
export type Row = {
  key: string;
  description: string;
  qty: string;
  unit: Money | null;
  tax: string;
  original?: Pick<LineInput, "service" | "code" | "discount_bps">;
};
export const emptyRow = (): Row => ({
  key: crypto.randomUUID(),
  description: "",
  qty: "1",
  unit: null,
  tax: "",
});

export function offerRows(o: Obj): Row[] {
  const lines = o.fields.lines as LineInput[];
  return lines.map(({ description, qty, unit_minor, tax_bps, code, service, discount_bps }) => ({
    key: crypto.randomUUID(),
    description,
    qty: String(qty ?? 1),
    unit: unit_minor == null ? null : { minor: unit_minor, currency: String(o.fields.currency) },
    tax: tax_bps ? String(tax_bps / 100) : "",
    original: { code, service, discount_bps },
  }));
}

export function rowsReady(rows: Row[]) {
  return (
    rows.length > 0 &&
    rows.every(
      (r) =>
        r.description.trim() &&
        r.unit &&
        Number.isSafeInteger(Number(r.qty)) &&
        Number(r.qty) > 0 &&
        (!r.tax || /^\d+(?:\.\d{1,2})?$/.test(r.tax)),
    )
  );
}
export function toLines(rows: Row[]): LineInput[] {
  return rows.map((r) => ({
    ...r.original,
    description: r.description.trim(),
    qty: Number(r.qty) || 1,
    unit_minor: r.unit?.minor ?? 0,
    tax_bps: Math.round((Number(r.tax) || 0) * 100),
  }));
}

/** What is being sold: a description, how many, the price of one, and the tax rate if there is one. */
export function LinesEditor({
  rows,
  onChange,
  currency,
}: {
  rows: Row[];
  onChange: (r: Row[]) => void;
  currency: string;
}) {
  const set = (i: number, patch: Partial<Row>) =>
    onChange(rows.map((r, j) => (j === i ? { ...r, ...patch } : r)));
  return (
    <fieldset className="flex flex-col gap-3">
      <legend className="mb-1 text-sm font-medium">{t("What is being sold")}</legend>
      {rows.map((r, i) => (
        <div key={r.key} className="grid grid-cols-[1fr_auto] gap-2 border-b border-line pb-3 last:border-0">
          {r.original?.discount_bps ? (
            <p className="col-span-2 text-sm text-fg2">
              {t("Discount kept at {rate}%", { rate: r.original.discount_bps / 100 })}
            </p>
          ) : null}
          <Field label={t("Description")}>
            <Input value={r.description} onChange={(e) => set(i, { description: e.target.value })} />
          </Field>
          {rows.length > 1 ? (
            <IconButton
              icon={X}
              label={t("Remove this line")}
              size="sm"
              className="mt-6"
              onClick={() => onChange(rows.filter((_, j) => j !== i))}
            />
          ) : (
            <span />
          )}
          <div className="col-span-2 grid grid-cols-3 gap-2">
            <Field label={t("How many")}>
              <Input
                inputMode="decimal"
                className="nums"
                value={r.qty}
                onChange={(e) => set(i, { qty: e.target.value })}
              />
            </Field>
            <Field label={t("Price of one")}>
              <MoneyInput value={r.unit} onChange={(unit) => set(i, { unit })} currency={currency} />
            </Field>
            <Field label={t("Tax %")} optional>
              <Input
                inputMode="decimal"
                className="nums"
                value={r.tax}
                onChange={(e) => set(i, { tax: e.target.value })}
              />
            </Field>
          </div>
        </div>
      ))}
      <Button size="sm" icon={Plus} className="self-start" onClick={() => onChange([...rows, emptyRow()])}>
        {t("Add a line")}
      </Button>
    </fieldset>
  );
}

/** What each kind of money record is called. */
export const KINDS: Record<string, () => string> = {
  offer: () => t("Offer"),
  order: () => t("Order"),
  recurring_plan: () => t("Repeating bill"),
  expense: () => t("Expense"),
  payment: () => t("Payment"),
  refund: () => t("Refund"),
  credit_note: () => t("Credit note"),
  invoice: () => t("Invoice"),
  customer: () => t("Customer"),
};

/** A calendar day as the person sees it on their own clock, `2026-12-17`. (`toISOString` gives the UTC day, a day behind for the first hours of an Indian morning.) */
export function localDay(d: Date = new Date()): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
