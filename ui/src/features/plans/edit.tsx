/** Changing a part of the plan by hand. It is the person's plan: what they write is taken as written. */
import { Plus, Trash2 } from "lucide-react";
import { type FormEvent, useState } from "react";
import type { Plan } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, IconButton, Input, Select, Textarea } from "@/kit";
import { bodyOf, sectionName } from "./words";

type Shown = "text" | "long" | "date" | "number" | "who";
type Col = { key: string; label: string; as?: Shown };
type Shape =
  { as: "text" } | { as: "lines" } | { as: "fields"; cols: Col[] } | { as: "rows"; cols: Col[]; one: string };

const shapes = {
  title: { as: "text" },
  problem: { as: "text" },
  offer: { as: "text" },
  why_you: { as: "text" },
  pricing: { as: "text" },
  reach: { as: "lines" },
  delivery: { as: "lines" },
  day: { as: "lines" },
  numbers: { as: "lines" },
  customers: {
    as: "fields",
    cols: [
      { key: "who", label: "Who they are", as: "long" },
      { key: "found", label: "Where they can be found", as: "long" },
      { key: "example", label: "One of them", as: "long" },
    ],
  },
  milestones: {
    as: "rows",
    one: "Step",
    cols: [
      { key: "what", label: "What" },
      { key: "by", label: "By", as: "date" },
      { key: "sign", label: "How we see it" },
    ],
  },
  duties: {
    as: "rows",
    one: "Duty",
    cols: [
      { key: "who", label: "Who", as: "who" },
      { key: "does", label: "Does what" },
    ],
  },
  risks: {
    as: "rows",
    one: "Risk",
    cols: [
      { key: "what", label: "What could go wrong" },
      { key: "sign", label: "What we would see first" },
      { key: "then", label: "What to do then" },
    ],
  },
  quality: {
    as: "rows",
    one: "Check",
    cols: [
      { key: "what", label: "What has to be right" },
      { key: "evidence", label: "What shows it" },
    ],
  },
  week: {
    as: "rows",
    one: "Goal",
    cols: [
      { key: "what", label: "Goal" },
      { key: "target", label: "How many", as: "number" },
    ],
  },
  first_task: {
    as: "fields",
    cols: [
      { key: "title", label: "What it is" },
      { key: "brief", label: "Everything needed to do it", as: "long" },
      { key: "outcome", label: "What there is to look at afterwards", as: "long" },
    ],
  },
  agents: {
    as: "rows",
    one: "Agent",
    cols: [
      { key: "name", label: "Name" },
      { key: "role", label: "Job" },
      { key: "instructions", label: "What it is told", as: "long" },
    ],
  },
  figures: {
    as: "fields",
    cols: [
      { key: "price", label: "What one customer pays", as: "number" },
      { key: "customers", label: "Customers in a month", as: "number" },
      { key: "hours_each", label: "Your hours for one customer", as: "number" },
      { key: "hours_other", label: "Your other hours in a month", as: "number" },
    ],
  },
} satisfies Record<string, Shape>;
export type Part = keyof typeof shapes;
export const canEdit = (part: string): part is Part => Object.hasOwn(shapes, part);

type Values = Record<string, string>;
const text = (v: unknown) => (typeof v === "string" || typeof v === "number" ? String(v) : "");

/** What stands there now, as the form shows it. */
function now(plan: Plan, part: Part): string | Values | Values[] {
  const b = plan.body as unknown as Record<string, unknown>;
  const shape: Shape = shapes[part];
  if (part === "figures") {
    const f = plan.body.figures;
    return {
      price: text(f?.price.amount),
      customers: text(f?.customers.number),
      hours_each: text(f?.hours_each.number),
      hours_other: text(f?.hours_other?.number),
    };
  }
  const value = part === "agents" ? bodyOf(plan).parts.agents : b[part];
  const pick = (cols: Col[], v: unknown): Values =>
    Object.fromEntries(cols.map((c) => [c.key, text((v as Record<string, unknown> | null)?.[c.key])]));
  if (shape.as === "text") return text(value);
  if (shape.as === "lines") return (value as string[]).join("\n");
  if (shape.as === "fields") return pick(shape.cols, value);
  return (value as unknown[]).map((v) => pick(shape.cols, v));
}

/** Only what the person changed, in the engine's shape. A number they typed is theirs, not an estimate. */
function change(plan: Plan, part: Part, v: string | Values | Values[]): Record<string, unknown> {
  const shape: Shape = shapes[part];
  const was = now(plan, part);
  if (part === "figures") {
    const [a, b] = [v as Values, was as Values];
    const mine = (k: string) => a[k]?.trim() && a[k] !== b[k];
    return {
      figures: {
        ...(mine("price") && { price: { amount: a.price?.trim(), basis: "person" } }),
        ...Object.fromEntries(
          ["customers", "hours_each", "hours_other"]
            .filter(mine)
            .map((k) => [k, { number: Number(a[k]), basis: "person" }]),
        ),
      },
    };
  }
  if (typeof v === "string")
    return {
      [part]:
        shape.as === "lines"
          ? v
              .split("\n")
              .map((l) => l.trim())
              .filter(Boolean)
          : v.trim(),
    };
  if (!Array.isArray(v)) return { [part]: { ...(part === "first_task" && plan.body.first_task), ...v } };
  const rows = v.filter((r) => Object.values(r).some((x) => x.trim()));
  if (part === "agents") return { parts: { agents: rows } };
  if (part === "week")
    return { week: rows.map((r) => ({ ...r, target: Math.round(Number(r.target)) || 0 })) };
  return { [part]: rows };
}

export function EditPart({ plan, part, onClose }: { plan: Plan; part: Part; onClose: () => void }) {
  const shape: Shape = shapes[part];
  const [value, setValue] = useState(() => now(plan, part));
  const save = useAction("plans.save", { onSuccess: onClose });
  const names = ["you", "Chausar", ...bodyOf(plan).parts.agents.map((a) => a.name)];
  const name = part === "agents" ? t("Agents") : sectionName(part);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate({
      id: plan.id,
      changes: change(plan, part, value),
      why: t("Changed by hand: {part}", { part: name }),
    });
  };
  const fields = (cols: Col[], v: Values, set: (v: Values) => void) =>
    cols.map((c) => (
      <Field key={c.key} label={t(c.label)}>
        <Entry col={c} value={v[c.key] ?? ""} names={names} onChange={(x) => set({ ...v, [c.key]: x })} />
      </Field>
    ));
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={name}
      about={
        save.error && (
          <span role="alert" className="text-fail">
            {save.error.message}
          </span>
        )
      }
      width="md"
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="part" busy={save.isPending}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id="part" onSubmit={submit} className="flex flex-col gap-4">
        {typeof value === "string" ? (
          <Field label={shape.as === "lines" ? t("One on each line") : name}>
            <Textarea
              autoFocus
              rows={shape.as === "lines" ? 6 : 4}
              value={value}
              onChange={(e) => setValue(e.target.value)}
            />
          </Field>
        ) : Array.isArray(value) && shape.as === "rows" ? (
          <>
            {value.map((row, i) => (
              <fieldset key={i} className="flex flex-col gap-3 border-b border-line pb-3">
                <legend className="sr-only">{`${t(shape.one)} ${i + 1}`}</legend>
                {fields(shape.cols, row, (r) => setValue(value.map((x, j) => (j === i ? r : x))))}
                <IconButton
                  size="sm"
                  className="self-end"
                  icon={Trash2}
                  label={t("Take away {name}", { name: Object.values(row).find(Boolean) ?? t(shape.one) })}
                  onClick={() => setValue(value.filter((_, j) => j !== i))}
                />
              </fieldset>
            ))}
            <Button
              icon={Plus}
              className="self-start"
              onClick={() =>
                setValue([
                  ...value,
                  Object.fromEntries(shape.cols.map((c) => [c.key, c.as === "who" ? "you" : ""])),
                ])
              }
            >
              {t("Add one")}
            </Button>
          </>
        ) : (
          shape.as === "fields" && !Array.isArray(value) && fields(shape.cols, value, setValue)
        )}
      </form>
    </Dialog>
  );
}

function Entry({
  col,
  value,
  names,
  onChange,
}: {
  col: Col;
  value: string;
  names: string[];
  onChange: (v: string) => void;
}) {
  if (col.as === "who")
    return (
      <Select
        label={t(col.label)}
        value={value}
        onChange={onChange}
        options={names.map((n) => ({ value: n, label: n === "you" ? t("You") : n }))}
      />
    );
  if (col.as === "long")
    return <Textarea rows={3} value={value} onChange={(e) => onChange(e.target.value)} />;
  return (
    <Input
      type={col.as === "date" ? "date" : "text"}
      inputMode={col.as === "number" ? "decimal" : undefined}
      value={value}
      onChange={(e) => onChange(e.target.value)}
    />
  );
}
