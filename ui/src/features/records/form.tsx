/** Adding or changing a record: the form is made from the kind's own fields, so every kind has one. */
import { type FormEvent, useState } from "react";
import type { FieldDef, Money, Object as Obj, TypeDef } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, MoneyInput, Select, Textarea } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCurrency } from "../money/parts";
import { addWords, placeOf, typed } from "./kinds";
import { label } from "./value";

type Draft = Record<string, unknown>;

/** The records a relation can point at, by name. Several kinds may be allowed. */
function Pick({ f, value, onChange }: { f: FieldDef; value: unknown; onChange: (v: string | null) => void }) {
  const a = useOp("objects.query", {
    type: f.to?.[0] ?? "customer",
    sort: [{ field: "title", dir: "asc" }],
    limit: 300,
  });
  const b = useOp(
    "objects.query",
    { type: f.to?.[1] ?? "customer", sort: [{ field: "title", dir: "asc" }], limit: 300 },
    { enabled: (f.to?.length ?? 0) > 1 },
  );
  const rows = [...(a.data?.rows ?? []), ...((f.to?.length ?? 0) > 1 ? (b.data?.rows ?? []) : [])];
  return (
    <Select
      value={typeof value === "string" ? value : null}
      onChange={onChange}
      placeholder={rows.length ? t("Choose") : t("Nothing to choose from yet")}
      options={rows.map((r) => ({ value: r.id, label: r.title || t("Untitled") }))}
    />
  );
}

function Control({
  f,
  draft,
  set,
  currency,
}: {
  f: FieldDef;
  draft: Draft;
  set: (v: unknown) => void;
  currency: string;
}) {
  const v = draft[f.key];
  const text = typeof v === "string" ? v : typeof v === "number" ? String(v) : "";
  switch (f.kind) {
    case "long_text":
      return <Textarea value={text} onChange={(e) => set(e.target.value)} />;
    case "boolean":
      return <Checkbox label={f.title} checked={v === true} onChange={set} />;
    case "select":
      return (
        <Select
          value={text || null}
          onChange={set}
          options={(f.options ?? []).map((o) => ({ value: o, label: label(o) }))}
        />
      );
    case "multi_select": {
      const on = Array.isArray(v) ? (v as string[]) : [];
      return (
        <div className="flex flex-wrap gap-x-4 gap-y-2">
          {(f.options ?? []).map((o) => (
            <Checkbox
              key={o}
              label={label(o)}
              checked={on.includes(o)}
              onChange={(x) => set(x ? [...on, o] : on.filter((y) => y !== o))}
            />
          ))}
        </div>
      );
    }
    case "money":
      return (
        <MoneyInput value={(v as Money | null | undefined) ?? null} onChange={set} currency={currency} />
      );
    case "date":
      return <Input type="date" value={text} onChange={(e) => set(e.target.value)} />;
    case "integer":
    case "number":
      return (
        <Input inputMode="decimal" className="nums" value={text} onChange={(e) => set(e.target.value)} />
      );
    case "relation":
      return <Pick f={f} value={v} onChange={set} />;
    default:
      return (
        <Input
          type={f.kind === "email" ? "email" : f.kind === "url" ? "url" : "text"}
          inputMode={f.kind === "phone" ? "tel" : undefined}
          value={text}
          onChange={(e) => set(e.target.value)}
        />
      );
  }
}

/** What was typed, as the engine expects it, leaving out what was left empty. */
function read(fields: FieldDef[], draft: Draft): Draft {
  const out: Draft = {};
  for (const f of fields) {
    const v = draft[f.key];
    if (f.kind === "boolean") {
      if (v !== undefined) out[f.key] = v === true;
      continue;
    }
    if (v === undefined || v === null || v === "" || (Array.isArray(v) && !v.length)) continue;
    if (f.kind === "integer" || f.kind === "number") {
      const n = Number(String(v).replaceAll(",", ""));
      if (Number.isFinite(n)) out[f.key] = n;
      continue;
    }
    out[f.key] = typeof v === "string" ? v.trim() : v;
  }
  return out;
}

const missing = (fields: FieldDef[], values: Draft) =>
  fields.find((f) => f.required && f.kind !== "boolean" && values[f.key] === undefined);

export function RecordDialog({ kind, record, close }: { kind: TypeDef; record?: Obj; close: () => void }) {
  const currency = useCurrency();
  const fields = kind.fields.filter(typed);
  const [draft, setDraft] = useState<Draft>(() => ({ ...record?.fields }));
  const done = (o: Obj) => {
    close();
    if (!record) openPanel(placeOf(o), o.id);
  };
  const add = useAction("objects.create", { quiet: true, onSuccess: done });
  const change = useAction("objects.update", { quiet: true, onSuccess: done });
  const run = record ? change : add;
  const values = read(fields, draft);
  const lacking = missing(fields, values);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (lacking) return;
    if (record) {
      // Only what changed, so someone else's edit to another field is not overwritten.
      const changed = Object.fromEntries(
        fields
          .filter(
            (f) => JSON.stringify(values[f.key] ?? null) !== JSON.stringify(record.fields[f.key] ?? null),
          )
          .map((f) => [f.key, values[f.key] ?? null]),
      );
      change.mutate({ id: record.id, fields: changed, version: record.version });
    } else add.mutate({ type: kind.name, fields: values });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={record ? t("Change this {kind}", { kind: kind.title.toLowerCase() }) : addWords(kind)}
      width="lg"
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            type="submit"
            form="record-form"
            busy={run.isPending}
            why={lacking && t("{field} is needed first", { field: lacking.title })}
          >
            {record ? t("Save") : t("Add")}
          </Button>
        </>
      }
    >
      <form id="record-form" onSubmit={submit} className="flex flex-col gap-3">
        {fields.map((f) =>
          f.kind === "boolean" ? (
            <Control
              key={f.key}
              f={f}
              draft={draft}
              currency={currency}
              set={(v) => setDraft({ ...draft, [f.key]: v })}
            />
          ) : (
            <Field key={f.key} label={f.title} optional={!f.required} hint={f.help}>
              <Control
                f={f}
                draft={draft}
                currency={currency}
                set={(v) => setDraft({ ...draft, [f.key]: v })}
              />
            </Field>
          ),
        )}
        {run.error && <ErrorNote error={run.error} />}
      </form>
    </Dialog>
  );
}
