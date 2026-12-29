/** Adding or changing a record: the form is made from the kind's own fields, so every kind has one. */
import { type FormEvent, useId, useRef, useState } from "react";
import type { FieldDef, Money, Object as Obj, TypeDef } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, MoneyInput, Select, Textarea } from "@/kit";
import { openPanel } from "@/shell/panel";
import { ReviewEdit, carryEdits, versionConflict } from "../customers/review-edit";
import { LeadSourceSelect } from "../customers/lead-source";
import { useMay } from "@/shell/role";
import { addWords, fieldName, placeOf, typed } from "./kinds";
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
  leadSourceField = false,
}: {
  f: FieldDef;
  draft: Draft;
  set: (v: unknown) => void;
  currency: string;
  leadSourceField?: boolean;
}) {
  const v = draft[f.key];
  const text = typeof v === "string" ? v : typeof v === "number" ? String(v) : "";
  switch (f.kind) {
    case "long_text":
      return <Textarea value={text} onChange={(e) => set(e.target.value)} />;
    case "boolean":
      return <Checkbox label={f.title} checked={v === true} onChange={set} />;
    case "select":
      if (leadSourceField) {
        if (!f.options?.length) return <Input value={text} onChange={(e) => set(e.target.value)} />;
        return <LeadSourceSelect value={text || null} sources={f.options} onChange={set} />;
      }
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
          type={f.kind === "email" ? "email" : f.kind === "url" ? "url" : f.kind === "phone" ? "tel" : "text"}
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
    if (
      v === undefined ||
      v === null ||
      (typeof v === "string" && !v.trim()) ||
      (Array.isArray(v) && !v.length)
    )
      continue;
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
  const form = useRef<HTMLFormElement>(null);
  const formId = useId();
  const [expanded, setExpanded] = useState(false);
  const fields = kind.fields
    .filter(typed)
    .filter(
      (f) => kind.name !== "customer" || f.key !== "tags" || f.options?.length || f.required || !!record,
    );
  const mayReadGoal = useMay("money.goal");
  const currency =
    useOp("money.goal", {}, { enabled: mayReadGoal && fields.some((f) => f.kind === "money") }).data
      ?.currency ?? "INR";
  const contact = kind.name === "customer" || kind.name === "lead";
  const primary = (f: FieldDef) =>
    record ||
    !contact ||
    f.required ||
    !["person", "organisation", "region", "country", "tax_id", "since", "tags", "notes"].includes(f.key);
  const other = fields.filter((f) => !primary(f));

  const [opened, setOpened] = useState(() => record);
  const directory = ["customer", "lead", "person", "organisation", "commitment", "note"].includes(kind.name);
  const [draft, setDraft] = useState<Draft>(() => ({ ...opened?.fields }));
  const done = (o: Obj) => {
    close();
    if (!record) openPanel(placeOf(o), o.id);
  };
  const add = useAction("objects.create", { quiet: true });
  const change = useAction("objects.update", { quiet: true, onSuccess: done });
  const run = record ? change : add;
  const stale =
    directory && opened && record && (versionConflict(change.error) || record.version > opened.version);
  const values = read(fields, draft);
  const lacking = missing(fields, values);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (lacking || run.isPending || stale) return;
    if (opened) {
      // Only what changed, so someone else's edit to another field is not overwritten.
      const changed = Object.fromEntries(
        fields
          .filter(
            (f) => JSON.stringify(values[f.key] ?? null) !== JSON.stringify(opened.fields[f.key] ?? null),
          )
          .map((f) => [f.key, values[f.key] ?? null]),
      );
      change.mutate({ id: opened.id, fields: changed, version: opened.version });
    } else add.mutate({ type: kind.name, fields: values }, { onSuccess: done });
  };
  const render = (f: FieldDef) =>
    f.kind === "boolean" ? (
      <Control
        key={f.key}
        f={f}
        draft={draft}
        currency={currency}
        set={(v) => setDraft({ ...draft, [f.key]: v })}
      />
    ) : (
      <Field key={f.key} label={fieldName(kind, f)} optional={!f.required} hint={f.help}>
        <Control
          f={f}
          draft={draft}
          currency={currency}
          leadSourceField={kind.name === "lead" && f.key === "source"}
          set={(v) => setDraft({ ...draft, [f.key]: v })}
        />
      </Field>
    );
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      onOpenAutoFocus={
        contact
          ? (e) => {
              const first = form.current?.querySelector("input");
              if (first) {
                e.preventDefault();
                first.focus();
              }
            }
          : undefined
      }
      title={
        record
          ? kind.name === "lead"
            ? t("Edit lead")
            : kind.name === "customer"
              ? t("Edit customer")
              : t("Change this {kind}", { kind: kind.title.toLowerCase() })
          : addWords(kind)
      }
      width="lg"
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            type="submit"
            form={formId}
            busy={run.isPending}
            disabled={stale}
            why={lacking && t("{field} is needed first", { field: fieldName(kind, lacking) })}
          >
            {record ? t("Save") : t("Add")}
          </Button>
        </>
      }
    >
      <form ref={form} id={formId} onSubmit={submit} className="flex flex-col gap-3">
        {fields.filter(primary).map(render)}
        {other.length > 0 && (
          <details onToggle={(e) => setExpanded(e.currentTarget.open)}>
            <summary className="cursor-pointer rounded-sm py-1 text-fg2">{t("More details")}</summary>
            {expanded && <div className="mt-3 flex flex-col gap-3">{other.map(render)}</div>}
          </details>
        )}
        {stale && opened ? (
          <ReviewEdit
            opened={opened}
            fields={fields}
            accept={(latest) => {
              setDraft(carryEdits(opened.fields, draft, latest.fields));
              setOpened(latest);
              change.reset();
            }}
          />
        ) : (
          run.error && <ErrorNote error={run.error} />
        )}
      </form>
    </Dialog>
  );
}
