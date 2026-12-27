/**
 * A form from a JSON Schema: what the engine publishes for every operation. Plain fields get plain
 * controls; anything nested falls back to JSON so nothing is unreachable.
 */
import { useState } from "react";
import { t } from "@/i18n";
import { Checkbox, Field, Input, Select, Textarea } from "./field";

type Schema = {
  type?: string | string[];
  properties?: Record<string, Schema>;
  required?: string[];
  enum?: unknown[];
  anyOf?: Schema[];
  oneOf?: Schema[];
  $ref?: string;
  $defs?: Record<string, Schema>;
  description?: string;
  default?: unknown;
  const?: unknown;
  items?: Schema;
};
export type FieldKind = "text" | "long" | "number" | "yes" | "choice" | "list" | "json";
export type FormField = {
  name: string;
  kind: FieldKind;
  required: boolean;
  hint?: string;
  options?: string[];
  integer?: boolean;
};

const LONG = /^(body|text|prompt|instructions|description|content|note|personality|outcome)$/;

export function fieldsOf(schema: unknown): FormField[] {
  const root = schema as Schema;
  const deref = (s: Schema): Schema => {
    const name = s.$ref?.split("/").pop();
    return name ? { description: s.description, ...root.$defs?.[name] } : s;
  };
  const plain = (s: Schema): Schema => {
    const d = deref(s);
    const options = (d.anyOf ?? d.oneOf)?.map(deref).filter((x) => x.type !== "null");
    return options?.length === 1 ? { description: d.description, ...options[0] } : d;
  };
  return Object.entries(root.properties ?? {}).map(([name, raw]) => {
    const s = plain(raw);
    const type = Array.isArray(s.type) ? s.type.find((x) => x !== "null") : s.type;
    const consts = s.oneOf?.map((o) => deref(o).const).filter((c) => typeof c === "string");
    const options = (s.enum?.filter((e) => typeof e === "string") ?? consts) as string[] | undefined;
    const kind: FieldKind = options?.length
      ? "choice"
      : type === "string"
        ? LONG.test(name)
          ? "long"
          : "text"
        : type === "integer" || type === "number"
          ? "number"
          : type === "boolean"
            ? "yes"
            : type === "array" && plain(s.items ?? {}).type === "string"
              ? "list"
              : "json";
    return {
      name,
      kind,
      required: root.required?.includes(name) ?? false,
      hint: raw.description ?? s.description,
      options,
      integer: type === "integer",
    };
  });
}

export type FormValue = Record<string, string | boolean>;
/** What was typed, as the operation expects it. Throws a sentence naming the field that is wrong. */
export function readForm(fields: FormField[], value: FormValue): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const f of fields) {
    const v = value[f.name];
    if (f.kind === "yes") {
      if (v !== undefined) out[f.name] = v === true;
      continue;
    }
    const text = typeof v === "string" ? v.trim() : "";
    if (!text) {
      if (f.required) throw new Error(t("{field} is needed.", { field: nice(f.name) }));
      continue;
    }
    if (f.kind === "number") {
      const n = Number(text.replaceAll(",", ""));
      if (!Number.isFinite(n) || (f.integer && !Number.isInteger(n)))
        throw new Error(t("{field} must be a number.", { field: nice(f.name) }));
      out[f.name] = n;
    } else if (f.kind === "list") {
      out[f.name] = text
        .split(/[\n,]/)
        .map((s) => s.trim())
        .filter(Boolean);
    } else if (f.kind === "json") {
      try {
        out[f.name] = JSON.parse(text);
      } catch {
        throw new Error(t("{field} is not written correctly.", { field: nice(f.name) }));
      }
    } else out[f.name] = text;
  }
  return out;
}
export const nice = (name: string) => {
  const s = name.replaceAll("_", " ").replace(/ id$/, "");
  return s.charAt(0).toUpperCase() + s.slice(1);
};

export function useForm(fields: FormField[], initial: FormValue = {}) {
  const [value, setValue] = useState<FormValue>(initial);
  return {
    value,
    set: (name: string, v: string | boolean) => setValue((x) => ({ ...x, [name]: v })),
    read: () => readForm(fields, value),
  };
}

export function FormFields({ fields, form }: { fields: FormField[]; form: ReturnType<typeof useForm> }) {
  return fields.map((f, n) => {
    const v = form.value[f.name];
    const text = typeof v === "string" ? v : "";
    if (f.kind === "yes")
      return (
        <Checkbox
          key={f.name}
          label={nice(f.name)}
          checked={v === true}
          onChange={(on) => form.set(f.name, on)}
        />
      );
    return (
      <Field key={f.name} label={nice(f.name)} hint={f.hint} optional={!f.required}>
        {f.kind === "choice" ? (
          <Select
            value={text}
            onChange={(x) => form.set(f.name, x)}
            options={(f.options ?? []).map((o) => ({ value: o, label: nice(o) }))}
          />
        ) : f.kind === "long" || f.kind === "json" ? (
          <Textarea
            value={text}
            className={f.kind === "json" ? "font-mono text-sm" : undefined}
            placeholder={f.kind === "json" ? "{ }" : undefined}
            onChange={(e) => form.set(f.name, e.target.value)}
          />
        ) : (
          <Input
            autoFocus={n === 0}
            inputMode={f.kind === "number" ? "decimal" : undefined}
            placeholder={f.kind === "list" ? t("Separate with commas") : undefined}
            value={text}
            onChange={(e) => form.set(f.name, e.target.value)}
          />
        )}
      </Field>
    );
  });
}
