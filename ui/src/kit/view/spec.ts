/**
 * The declarative views agents may put in a conversation, dashboard or report: data in, our own
 * components out. No HTML, no code, no addresses to fetch from. The engine checks every spec when
 * it is written; this reads it again so an older or imported one shows less instead of breaking.
 */
import { validForm } from "./form";
import type { Money } from "@/contracts";

export type Value = string | number | boolean | null | Money;
export type ViewTone = "neutral" | "good" | "warn" | "bad" | "info";
/** Pressing it is the owner calling this operation. `does` is its real name, from the engine. */
export type Press = { op: string; input: Record<string, unknown>; does?: string; effect?: string };
export type FieldKind =
  "text" | "long_text" | "number" | "date" | "select" | "multi_select" | "checkbox" | "email" | "phone";
export type ViewField = {
  name: string;
  label: string;
  kind: FieldKind;
  options: string[];
  required: boolean;
  value?: unknown;
  hint?: string;
};
export type Point = Record<string, unknown>;
export type View =
  | { type: "stack" | "row"; items: View[] }
  | { type: "text"; text: string; size: "small" | "normal" | "heading"; tone?: ViewTone }
  | { type: "stat"; label: string; value: string; delta?: string; tone?: ViewTone; hint?: string }
  | { type: "table"; columns: { key: string; label: string; numeric: boolean }[]; rows: Point[] }
  | {
      type: "chart";
      kind: "line" | "bar" | "area" | "pie";
      x: string;
      series: { key: string; label: string }[];
      data: Point[];
    }
  | {
      type: "list";
      items: { title: string; text?: string; badge?: string; press?: Press }[];
      ordered: boolean;
    }
  | { type: "form"; fields: ViewField[]; submit: Press; label: string }
  | { type: "button"; label: string; press: Press }
  | { type: "image"; file_id: string; alt: string }
  | { type: "progress"; label: string; value: number; max: number }
  | { type: "badge"; label: string; tone: ViewTone };

const raw = (v: unknown): Point | null =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Point) : null;
const str = (v: unknown): string | undefined =>
  typeof v === "string" ? v : typeof v === "number" ? String(v) : undefined;
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const each = <T>(v: unknown, f: (o: Point, i: number) => T | null): T[] =>
  list(v).flatMap((x, i) => {
    const o = raw(x);
    const out = o && f(o, i);
    return out ? [out] : [];
  });
const pick = <T extends string>(v: unknown, all: readonly T[], other: T): T =>
  all.includes(v as T) ? (v as T) : other;
const tones = ["neutral", "good", "warn", "bad", "info"] as const;
const tone = (v: unknown) => (v ? pick(v, tones, "neutral") : undefined);
const kinds = [
  "text",
  "long_text",
  "number",
  "date",
  "select",
  "multi_select",
  "checkbox",
  "email",
  "phone",
] as const;

export const isMoney = (v: unknown): v is Money => {
  const o = raw(v);
  return Boolean(
    o && Number.isSafeInteger(o.minor) && typeof o.currency === "string" && /^[A-Z]{3}$/.test(o.currency),
  );
};
function press(v: unknown): Press | undefined {
  const o = raw(v);
  const op = str(o?.op);
  if (!o || !op) return undefined;
  return { op, input: raw(o.input) ?? {}, does: str(o.does), effect: str(o.effect) };
}

const DEPTH = 8;

export function readView(v: unknown, depth = 1): View | null {
  const o = raw(v);
  if (!o || depth > DEPTH) return null;
  const label = str(o.label);
  switch (o.type) {
    case "stack":
    case "row": {
      const items = list(o.items).flatMap((c) => readView(c, depth + 1) ?? []);
      return items.length ? { type: o.type, items } : null;
    }
    case "text": {
      const text = str(o.text);
      const size = pick(o.size, ["small", "normal", "heading"] as const, "normal");
      return text ? { type: "text", text, size, tone: tone(o.tone) } : null;
    }
    case "stat": {
      const value = isMoney(o.value) ? undefined : str(o.value);
      if (!label || value === undefined) return null;
      return { type: "stat", label, value, delta: str(o.delta), tone: tone(o.tone), hint: str(o.hint) };
    }
    case "table": {
      const rows = each(o.rows, (r) => r);
      const columns = each(o.columns, (c) => {
        const key = str(c.key);
        return key ? { key, label: str(c.label) ?? key, numeric: c.numeric === true } : null;
      });
      return columns.length ? { type: "table", columns, rows } : null;
    }
    case "chart": {
      const series = each(o.series, (s) => {
        const key = str(s.key);
        return key ? { key, label: str(s.label) ?? key } : null;
      });
      const data = each(o.data, (d) => d);
      const x = str(o.x);
      if (!x || !series.length || !data.length) return null;
      return {
        type: "chart",
        kind: pick(o.kind, ["line", "bar", "area", "pie"] as const, "bar"),
        x,
        series,
        data,
      };
    }
    case "list": {
      const items = each(o.items, (i) => {
        const title = str(i.title);
        return title ? { title, text: str(i.text), badge: str(i.badge), press: press(i.press) } : null;
      });
      return items.length ? { type: "list", items, ordered: o.ordered === true } : null;
    }
    case "form": {
      const submit = press(o.submit);
      const fixed = raw(o.submit)?.input;
      if (
        !submit ||
        (fixed != null && !raw(fixed)) ||
        !Array.isArray(o.fields) ||
        o.fields.length > 50 ||
        typeof o.label !== "string"
      )
        return null;
      const fields = each(o.fields, (f): ViewField | null => {
        const name = f.name;
        if (
          typeof name !== "string" ||
          typeof f.label !== "string" ||
          !kinds.includes(f.kind as FieldKind) ||
          (f.hint != null && typeof f.hint !== "string") ||
          (f.options !== undefined &&
            (!Array.isArray(f.options) || f.options.some((v) => typeof v !== "string"))) ||
          (f.required !== undefined && typeof f.required !== "boolean")
        )
          return null;
        return {
          name,
          label: str(f.label) ?? name,
          kind: pick(f.kind, kinds, "text"),
          options: list(f.options).flatMap((x) => str(x) ?? []),
          required: f.required === true,
          value: f.value,
          hint: str(f.hint),
        };
      });
      return fields.length === o.fields.length && validForm(o.label, fields, submit)
        ? { type: "form", fields, submit, label: o.label }
        : null;
    }
    case "button": {
      const to = press(o.press);
      return to && label ? { type: "button", label, press: to } : null;
    }
    case "image": {
      const file_id = str(o.file_id);
      return file_id ? { type: "image", file_id, alt: str(o.alt) ?? "" } : null;
    }
    case "progress": {
      if (typeof o.value !== "number") return null;
      return {
        type: "progress",
        label: label ?? "",
        value: o.value,
        max: typeof o.max === "number" ? o.max : 100,
      };
    }
    case "badge":
      return label ? { type: "badge", label, tone: tone(o.tone) ?? "neutral" } : null;
    default:
      return null;
  }
}
