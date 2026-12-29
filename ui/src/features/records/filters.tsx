/** Narrowing a list: the filters in force as removable chips, and a dialog to add another. */
import { X } from "lucide-react";
import { useState } from "react";
import type { FieldDef, Filter, FilterOp, Money, TypeDef } from "@/contracts";
import { t } from "@/i18n";
import { Button, Dialog, Field, IconButton, Input, MoneyInput, Segmented, Select } from "@/kit";
import { useCurrency } from "../money/parts";
import { OP_WORDS, fieldName, needsValue, opsFor, sayFilter, stateTitle } from "./kinds";
import { leadSource } from "../customers/words";
import { label } from "./value";

const FILTERABLE = new Set([
  "text",
  "long_text",
  "email",
  "phone",
  "url",
  "select",
  "multi_select",
  "integer",
  "number",
  "money",
  "date",
  "boolean",
  "relation",
]);

/** What a list can be narrowed by: its state, then each field that holds a plain value. */
export function filterable(k: TypeDef): { key: string; title: string; kind: string; field?: FieldDef }[] {
  const out: { key: string; title: string; kind: string; field?: FieldDef }[] = [];
  if (k.states?.states.length) out.push({ key: "state", title: t("State"), kind: "state" });
  for (const f of k.fields)
    if (!f.removed && FILTERABLE.has(f.kind))
      out.push({ key: f.key, title: fieldName(k, f), kind: f.kind, field: f });
  return out;
}

export function Chips({
  kind,
  filters,
  onChange,
}: {
  kind: TypeDef;
  filters: Filter[];
  onChange: (f: Filter[]) => void;
}) {
  if (!filters.length) return null;
  return (
    <ul className="flex flex-wrap gap-2" aria-label={t("Filters in use")}>
      {filters.map((f, i) => (
        <li
          key={`${f.field}-${f.op}-${i}`}
          className="inline-flex items-center gap-1 rounded-md border border-line py-0.5 pr-0.5 pl-2 text-sm"
        >
          <span>{sayFilter(kind, f)}</span>
          <IconButton
            icon={X}
            size="sm"
            label={t("Remove filter: {filter}", { filter: sayFilter(kind, f) })}
            onClick={() => onChange(filters.filter((_, j) => j !== i))}
          />
        </li>
      ))}
    </ul>
  );
}

export function FilterDialog({
  kind,
  close,
  onAdd,
}: {
  kind: TypeDef;
  close: () => void;
  onAdd: (f: Filter) => void;
}) {
  const currency = useCurrency();
  const fields = filterable(kind);
  const [key, setKey] = useState<string | null>(null);
  const [op, setOp] = useState<FilterOp | null>(null);
  const [text, setText] = useState("");
  const [amount, setAmount] = useState<Money | null>(null);
  const [span, setSpan] = useState<"past" | "next">("past");
  const f = fields.find((x) => x.key === key);
  const ops = f ? opsFor(f.kind) : [];
  const use = op && ops.includes(op) ? op : (ops[0] ?? null);
  const value = (): unknown => {
    if (!f || !use || !needsValue(use)) return undefined;
    if (use === "within_days") return { [span]: Number(text) };
    if (f.kind === "money") return amount ? { minor: amount.minor, currency: amount.currency } : undefined;
    if (f.kind === "integer" || f.kind === "number") return text.trim() === "" ? undefined : Number(text);
    if (f.kind === "boolean") return text === "yes";
    return text.trim() === "" ? undefined : text.trim();
  };
  const v = value();
  const ready = Boolean(f && use && (!needsValue(use) || (v !== undefined && !Number.isNaN(v))));
  const options: string[] =
    f?.kind === "state" ? (kind.states?.states.map((s) => s.name) ?? []) : (f?.field?.options ?? []);
  const nameOf = (o: string) =>
    f?.kind === "state"
      ? stateTitle(kind, o)
      : kind.name === "lead" && f?.key === "source"
        ? leadSource(o)
        : label(o);
  const control = () => {
    if (!f || !use || !needsValue(use)) return null;
    if (use === "within_days")
      return (
        <div className="flex flex-col gap-3">
          <Segmented
            label={t("Which days")}
            value={span}
            onChange={setSpan}
            options={[
              { value: "past", label: t("The last days") },
              { value: "next", label: t("The next days") },
            ]}
          />
          <Field label={t("Number of days")}>
            <Input
              inputMode="numeric"
              className="nums"
              value={text}
              onChange={(e) => setText(e.target.value)}
            />
          </Field>
        </div>
      );
    if (f.kind === "select" || f.kind === "multi_select" || f.kind === "state")
      return (
        <Field label={t("Value")}>
          <Select
            value={text || null}
            onChange={setText}
            options={options.map((o) => ({ value: o, label: nameOf(o) }))}
          />
        </Field>
      );
    if (f.kind === "boolean")
      return (
        <Field label={t("Value")}>
          <Select
            value={text || null}
            onChange={setText}
            options={[
              { value: "yes", label: t("Yes") },
              { value: "no", label: t("No") },
            ]}
          />
        </Field>
      );
    if (f.kind === "money")
      return (
        <Field label={t("Amount")}>
          <MoneyInput value={amount} onChange={setAmount} currency={currency} />
        </Field>
      );
    return (
      <Field label={t("Value")}>
        <Input
          type={f.kind === "date" ? "date" : "text"}
          inputMode={f.kind === "integer" || f.kind === "number" ? "decimal" : undefined}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
      </Field>
    );
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Add a filter")}
      about={t("Only the records that match every filter are shown.")}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            why={!ready && t("Choose what to filter by, and what to compare it with")}
            onClick={() => {
              if (!f || !use) return;
              onAdd(v === undefined ? { field: f.key, op: use } : { field: f.key, op: use, value: v });
              close();
            }}
          >
            {t("Add filter")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label={t("Filter by")}>
          <Select
            value={key}
            onChange={(k) => {
              setKey(k);
              setOp(null);
              setText("");
              setAmount(null);
            }}
            options={fields.map((x) => ({ value: x.key, label: x.title }))}
          />
        </Field>
        {f && (
          <Field label={t("Where it")}>
            <Select
              value={use}
              onChange={setOp}
              options={ops.map((o) => ({ value: o, label: OP_WORDS[o]() }))}
            />
          </Field>
        )}
        {control()}
      </div>
    </Dialog>
  );
}
