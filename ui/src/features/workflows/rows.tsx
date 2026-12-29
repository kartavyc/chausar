/** Small editors that several steps share: checks, named values, form fields, choices. */
import { Plus, X } from "lucide-react";
import { type ComponentProps, type ReactNode, useId, useRef, useState } from "react";
import type { CheckRule, CompareOp, WorkflowField, WorkflowFieldKind } from "@/contracts";
import { t } from "@/i18n";
import { Button, Checkbox, Field, IconButton, Input, Select } from "@/kit";
import { sameValue } from "./drafts";
import { JsonInput, type ToolDrafts } from "./typed-tool-input";
import { freshId } from "./model";
import { ValueField } from "./values";
import { alone, compareWords } from "./words";

export function Part({ title, hint, children }: { title: string; hint?: ReactNode; children: ReactNode }) {
  const id = useId();
  return (
    <div role="group" aria-labelledby={id} className="flex flex-col gap-2">
      <div>
        <p id={id} className="font-medium">
          {title}
        </p>
        {hint && <p className="text-sm text-mute">{hint}</p>}
      </div>
      {children}
    </div>
  );
}
export const AddRow = ({ onClick, children }: { onClick: () => void; children: ReactNode }) => (
  <Button kind="ghost" size="sm" icon={Plus} onClick={onClick} className="-ml-2 self-start">
    {children}
  </Button>
);
const Gone = ({ label, onClick }: { label: string; onClick: () => void }) => (
  <IconButton icon={X} size="sm" label={label} onClick={onClick} className="mt-0.5" />
);

export const comparisonOptions = (): { value: CompareOp; label: string }[] =>
  (Object.keys(compareWords) as CompareOp[]).map((value) => ({ value, label: t(compareWords[value]) }));

export function Rules({
  rules,
  onChange,
  what = t("What to check"),
}: {
  rules: CheckRule[];
  onChange: (r: CheckRule[]) => void;
  what?: string;
}) {
  const set = (i: number, change: Partial<CheckRule>) =>
    onChange(rules.map((r, n) => (n === i ? { ...r, ...change } : r)));
  return (
    <div className="flex flex-col gap-2">
      {rules.map((r, i) => (
        <div key={i} className="flex items-start gap-1">
          <div className="flex min-w-0 flex-1 flex-col gap-1.5 rounded-md border border-line p-2">
            <ValueField
              bare
              label={what}
              placeholder={what}
              value={r.value}
              onChange={(value) => set(i, { value })}
            />
            <div className="flex gap-1.5">
              <Select
                label={t("How to compare")}
                value={r.op ?? "eq"}
                onChange={(op) => set(i, alone(op) ? { op, to: undefined } : { op })}
                options={comparisonOptions()}
                className="w-40! shrink-0"
              />
              {!alone(r.op ?? "eq") && (
                <ValueField
                  bare
                  label={t("Compare with")}
                  placeholder={t("Compare with")}
                  value={r.to}
                  onChange={(to) => set(i, { to })}
                  className="min-w-0 flex-1"
                />
              )}
            </div>
          </div>
          {rules.length > 1 && (
            <Gone label={t("Remove this check")} onClick={() => onChange(rules.filter((_, n) => n !== i))} />
          )}
        </div>
      ))}
      <AddRow onClick={() => onChange([...rules, { value: "", op: "eq", to: "" }])}>
        {t("Add a check")}
      </AddRow>
    </div>
  );
}

/** Editing a generated list or literal as ordinary text silently changes its
 * type. Keep the last applied value in the graph while the JSON is incomplete. */
export function LiteralField(
  props: Omit<ComponentProps<typeof ValueField>, "onChange"> & {
    onChange: (value: unknown) => void;
  },
) {
  const [drafts] = useState<ToolDrafts>(() => new Map());
  const { value, label, hint, error, onChange, className } = props;
  if (typeof value === "string" || value === undefined) return <ValueField {...props} />;
  return (
    <div className={"min-w-0 " + (className ?? "")}>
      <JsonInput
        path="literal"
        label={label}
        optional={!!props.optional}
        value={value}
        hint={typeof hint === "string" ? hint : ""}
        error={error}
        drafts={drafts}
        canReturn={false}
        onApply={onChange}
        onDiscard={() => {}}
      />
    </div>
  );
}

/** Names with a value each. Keeps an empty row while a name is being typed. */
export function Named({
  value,
  onChange,
  name = t("Name"),
  add = t("Add a value"),
}: {
  value: Record<string, unknown>;
  onChange: (v: Record<string, unknown>) => void;
  name?: string;
  add?: string;
}) {
  const make = (v: Record<string, unknown>) => Object.entries(v).map(([k, v]) => ({ k, v }));
  const [rows, setRows] = useState(() => make(value));
  const [applied, setApplied] = useState(value);
  if (!sameValue(applied, value)) {
    setApplied(value);
    setRows(make(value));
  }
  const duplicate = (entries: typeof rows) =>
    entries.some((r, i) => r.k.trim() && entries.some((x, j) => j < i && x.k.trim() === r.k.trim()));
  const put = (next: typeof rows) => {
    setRows(next);
    if (duplicate(next) || next.some((r) => !r.k.trim())) return;
    const nextValue = Object.fromEntries(next.map((r) => [r.k.trim(), r.v]));
    setApplied(nextValue);
    onChange(nextValue);
  };
  const set = (i: number, change: Partial<{ k: string; v: unknown }>) =>
    put(rows.map((r, n) => (n === i ? { ...r, ...change } : r)));
  return (
    <div className="flex flex-col gap-2">
      {rows.map((r, i) => (
        <div key={i} className="flex items-start gap-1.5">
          <Input
            aria-label={name}
            placeholder={name}
            value={r.k}
            onChange={(e) => set(i, { k: e.target.value })}
            className="w-32 shrink-0"
          />
          <LiteralField
            bare
            label={r.k || t("Value")}
            placeholder={t("Value")}
            value={r.v}
            onChange={(v) => set(i, { v })}
            className="flex-1"
          />
          <Gone
            label={t("Remove {name}", { name: r.k || t("this row") })}
            onClick={() => put(rows.filter((_, n) => n !== i))}
          />
        </div>
      ))}
      {duplicate(rows) ? (
        <p role="alert" className="text-sm text-fail">
          {t("Use a different name for each value. These edits have not been applied.")}
        </p>
      ) : (
        rows.some((r) => !r.k.trim()) && (
          <p role="status" className="text-sm text-mute">
            {t("Name each value or remove the empty row to apply these edits.")}
          </p>
        )
      )}
      <AddRow onClick={() => setRows([...rows, { k: "", v: "" }])}>{add}</AddRow>
    </div>
  );
}

const kinds: { value: WorkflowFieldKind; label: string }[] = [
  { value: "text", label: "Short text" },
  { value: "long_text", label: "Long text" },
  { value: "number", label: "Number" },
  { value: "integer", label: "Whole number" },
  { value: "yes_no", label: "Yes or no" },
  { value: "choice", label: "One of a list" },
  { value: "choices", label: "Several of a list" },
  { value: "date", label: "Date" },
  { value: "date_time", label: "Date and time" },
  { value: "list", label: "List" },
  { value: "file", label: "File" },
];
/** The fields of a form, or of an answer a model has to give. */
export function FieldsEditor({
  fields,
  onChange,
  add = t("Add a field"),
}: {
  fields: WorkflowField[];
  onChange: (f: WorkflowField[]) => void;
  add?: string;
}) {
  // Only the very first label of a field added here may supply its id.
  // Generated and restored ids such as "field_2" can already have consumers.
  const newField = useRef<string | null>(null);
  const set = (i: number, change: Partial<WorkflowField>) =>
    onChange(fields.map((f, n) => (n === i ? { ...f, ...change } : f)));
  return (
    <div className="flex flex-col gap-2">
      {fields.map((f, i) => (
        <div key={i} className="flex items-start gap-1">
          <div className="flex min-w-0 flex-1 flex-col gap-1.5 rounded-md border border-line p-2">
            <div className="flex gap-1.5">
              <Input
                aria-label={t("Name of the field")}
                placeholder={t("Name of the field")}
                value={f.label}
                onChange={(e) => set(i, { label: e.target.value })}
                onBlur={() => {
                  if (newField.current !== f.id) return;
                  newField.current = null;
                  if (f.label?.trim())
                    set(i, {
                      id: freshId(
                        fields.filter((_, n) => n !== i).map((x) => x.id),
                        f.label,
                        "field",
                      ),
                    });
                }}
              />
              <Select
                label={t("Kind of field")}
                value={f.kind ?? "text"}
                onChange={(kind) => set(i, { kind })}
                options={kinds.map((k) => ({ ...k, label: t(k.label) }))}
                className="w-36 shrink-0"
              />
            </div>
            {(f.kind === "choice" || f.kind === "choices") && (
              <Commas
                label={t("Choices, separated by commas")}
                value={f.options ?? []}
                onChange={(options) => set(i, { options })}
              />
            )}
            <Checkbox
              label={t("Must be filled in")}
              checked={f.required ?? false}
              onChange={(required) => set(i, { required })}
            />
          </div>
          <Gone
            label={t("Remove {name}", { name: f.label || t("this field") })}
            onClick={() => onChange(fields.filter((_, n) => n !== i))}
          />
        </div>
      ))}
      <AddRow
        onClick={() => {
          const id = freshId(
            fields.map((f) => f.id),
            "field",
          );
          newField.current = id;
          onChange([...fields, { id, label: "", kind: "text", required: false }]);
        }}
      >
        {add}
      </AddRow>
    </div>
  );
}
/** A list of short texts, typed with commas. Keeps what is typed until the field is left. */
export function Commas({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string[];
  onChange: (v: string[]) => void;
}) {
  const [text, setText] = useState<string | null>(null);
  const split = (s: string) =>
    s
      .split(",")
      .map((x) => x.trim())
      .filter(Boolean);
  return (
    <Input
      aria-label={label}
      placeholder={label}
      value={text ?? value.join(", ")}
      onChange={(e) => {
        setText(e.target.value);
        onChange(split(e.target.value));
      }}
      onBlur={() => setText(null)}
    />
  );
}

/** Buttons or cases: each has a label on screen and keeps its id, so its line stays connected. */
export function Labels<T extends { id: string; label?: string }>({
  items,
  onChange,
  make,
  add,
  remove,
  children,
}: {
  items: T[];
  onChange: (v: T[]) => void;
  make: (id: string) => T;
  add: string;
  remove: string;
  children?: (item: T, set: (change: Partial<T>) => void) => ReactNode;
}) {
  return (
    <div className="flex flex-col gap-2">
      {items.map((x, i) => {
        const set = (change: Partial<T>) =>
          onChange(items.map((y, n) => (n === i ? { ...y, ...change } : y)));
        return (
          <div key={x.id} className="flex items-start gap-1">
            <div className="flex min-w-0 flex-1 flex-col gap-1.5">
              <Input
                aria-label={t("Label")}
                placeholder={t("Label")}
                value={x.label ?? ""}
                onChange={(e) => set({ label: e.target.value } as Partial<T>)}
              />
              {children?.(x, set)}
            </div>
            <Gone label={remove} onClick={() => onChange(items.filter((_, n) => n !== i))} />
          </div>
        );
      })}
      <AddRow
        onClick={() =>
          onChange([
            ...items,
            make(
              freshId(
                items.map((x) => x.id),
                "way",
              ),
            ),
          ])
        }
      >
        {add}
      </AddRow>
    </div>
  );
}

const units = [
  { value: "s", label: "seconds" },
  { value: "m", label: "minutes" },
  { value: "h", label: "hours" },
  { value: "d", label: "days" },
  { value: "w", label: "weeks" },
];
/** `3d` as a number and a unit. */
export function Span({
  label,
  value,
  onChange,
  optional,
  hint,
}: {
  label: string;
  value: string | undefined;
  onChange: (v: string | undefined) => void;
  optional?: boolean;
  hint?: string;
}) {
  const m = /^\s*(\d*)\s*([smhdw]?)/.exec(value?.toLowerCase() ?? "");
  const [lastUnit, setUnit] = useState(m?.[2] || "d");
  const unit = m?.[2] || lastUnit;
  const n = m?.[1] ?? "";
  const put = (num: string, u: string) => onChange(num ? `${num}${u}` : undefined);
  return (
    <Field label={label} optional={optional} hint={hint}>
      <span className="flex gap-1.5">
        <Input
          inputMode="numeric"
          value={n}
          onChange={(e) => put(e.target.value.replace(/\D/g, "").slice(0, 6), unit)}
          className="w-20!"
        />
        <Select
          label={t("Unit")}
          value={unit}
          onChange={(u) => {
            setUnit(u);
            put(n, u);
          }}
          options={units.map((u) => ({ ...u, label: t(u.label) }))}
          className="w-32"
        />
      </span>
    </Field>
  );
}
