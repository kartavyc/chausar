import type { Money } from "@/contracts";
import { t } from "@/i18n";
import { show } from "@/kit/view/cells";
import { sensitive as sensitiveField } from "@/kit/view/form";
import { isMoney } from "@/kit/view/spec";

export const MAX_QUOTE_CHARS = 4000;
const MAX_FORM_JSON = 16_000;
const MAX_TABLE_JSON = 32_000;
const MAX_NUMBER_ABS = 1e12;
const RESERVED_KEYS = new Set(["__proto__", "prototype", "constructor"]);
const BLOCKED_KEY_RE = /token|cookie|authorization|credentials?|signature/i;
const ID_RE = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,47}$/;
const UNSAFE_INLINE_RE = /[\p{Cc}\p{Cs}\u200b\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/u;
// Chat forms and questions can also arrive with Hindi or mixed-language labels.
const privateLabel =
  /(?:api|एपीआई)[ _-]*(?:कुंजी|चाबी|की(?=\s*$|\s+(?:दर्ज|बताएँ|लिखें)))|निजी\s*कुंजी|सत्यापन\s*कोड|लॉगिन\s*कोड/i;
const sensitive = (text: string) => sensitiveField(text) || privateLabel.test(text);
const SECRET_VALUE_RE =
  /\bBearer\s+\S+|\bBasic\s+[A-Za-z0-9+/=]{16,}|-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----|(?:(?:token|secret|password|passwd|pwd|passcode|api[ _-]?key|authorization|cookie|private[ _-]?key|पासवर्ड|ओटीपी|(?:गुप्त|निजी)\s*कुंजी|(?:api|एपीआई)[ _-]*(?:कुंजी|चाबी|की)|(?:सत्यापन|लॉगिन)\s*कोड)["']?\s*(?:[:=]|\sis\s)\s*["']?[^\s"',}&]+)|\b(?:sk-|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA|ASIA|ya29\.)[A-Za-z0-9_-]{10,}|:\/\/[^/\s:]+:[^/\s@]+@/i;

export function hasSecretValue(value: string): boolean {
  return SECRET_VALUE_RE.test(value);
}

export function formHasSecretValues(spec: ReplyFormSpec, values: ReplyFormValues): boolean {
  return spec.fields.some((field) => {
    const val = values[field.id];
    if (typeof val === "string") return hasSecretValue(val);
    if (Array.isArray(val)) return val.some(hasSecretValue);
    return false;
  });
}
const CURRENCIES = new Set(Intl.supportedValuesOf?.("currency") ?? ["INR", "USD", "EUR", "JPY", "GBP"]);

export type ReplyFieldKind =
  | "text"
  | "long_text"
  | "number"
  | "date"
  | "select"
  | "segmented"
  | "choice"
  | "multi_select"
  | "checkbox"
  | "email"
  | "phone";

const FIELD_KINDS: ReadonlySet<string> = new Set<ReplyFieldKind>([
  "text",
  "long_text",
  "number",
  "date",
  "select",
  "segmented",
  "choice",
  "multi_select",
  "checkbox",
  "email",
  "phone",
]);

export type ReplyOption = { value: string; label: string; hint?: string };
export type ReplyFieldValue = string | boolean | string[];
export type ReplyFormValues = Record<string, ReplyFieldValue>;

export type ReplyFormField = {
  id: string;
  label: string;
  kind: ReplyFieldKind;
  required: boolean;
  hint?: string;
  placeholder?: string;
  options: ReplyOption[];
  min?: number;
  max?: number;
  unit?: string;
  value?: ReplyFieldValue;
};

export type ReplyFormSpec = {
  title: string;
  description?: string;
  fields: ReplyFormField[];
};

export type ReplyCell = string | number | boolean | null | Money;
export type ReplyTableColumn = { key: string; label: string; numeric: boolean };
export type ReplyTableSpec = {
  title: string;
  description?: string;
  selection: "multiple" | "single";
  filterBy?: string;
  columns: ReplyTableColumn[];
  rows: Record<string, ReplyCell>[];
};

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function hasOnlyKeys(obj: Record<string, unknown>, allowed: readonly string[]) {
  return Object.keys(obj).every((k) => allowed.includes(k));
}

function parseJson(source: string, limit: number): unknown {
  if (source.length > limit) return undefined;
  try {
    return JSON.parse(source) as unknown;
  } catch {
    return undefined;
  }
}

function safeInlineText(value: unknown, max: number): string | undefined {
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  if (!trimmed || value.length > max || UNSAFE_INLINE_RE.test(value) || SECRET_VALUE_RE.test(value))
    return undefined;
  return trimmed;
}

function safeMultilineText(value: unknown, max: number, allowEmpty = false): string | undefined {
  if (typeof value !== "string") return undefined;
  const normalized = value.replace(/\r\n?/g, "\n");
  if (
    normalized.length > max ||
    UNSAFE_INLINE_RE.test(normalized.replace(/\n/g, "")) ||
    SECRET_VALUE_RE.test(normalized) ||
    (!allowEmpty && !normalized.trim())
  )
    return undefined;
  return normalized;
}

function safeIdentifier(value: unknown): string | undefined {
  if (typeof value !== "string" || !ID_RE.test(value)) return undefined;
  const lower = value.toLowerCase();
  if (RESERVED_KEYS.has(lower) || BLOCKED_KEY_RE.test(value) || sensitive(value)) return undefined;
  return value;
}

export function isCalendarDate(value: string): boolean {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return false;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  if (year < 1900 || year > 2100 || month < 1 || month > 12 || day < 1 || day > 31) return false;
  const date = new Date(Date.UTC(year, month - 1, day));
  return date.getUTCFullYear() === year && date.getUTCMonth() === month - 1 && date.getUTCDate() === day;
}

export function parseStrictNumber(value: string): number | null {
  const trimmed = value.trim();
  if (!/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)$/.test(trimmed)) return null;
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed) || Math.abs(parsed) > MAX_NUMBER_ABS) return null;
  return parsed;
}

export function isValidEmail(value: string): boolean {
  const trimmed = value.trim();
  return trimmed.length <= 120 && /^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/.test(trimmed);
}

export function isValidPhone(value: string): boolean {
  const trimmed = value.trim();
  if (!/^\+?[\d\s().-]{7,24}$/.test(trimmed)) return false;
  const digits = trimmed.replace(/\D/g, "").length;
  return digits >= 7 && digits <= 15;
}

function parseOptions(kind: ReplyFieldKind, raw: unknown): ReplyOption[] | undefined {
  if (!Array.isArray(raw)) return undefined;
  const [minCount, maxCount, labelMax] =
    kind === "segmented"
      ? [2, 5, 32]
      : kind === "choice"
        ? [2, 12, 80]
        : kind === "multi_select"
          ? [1, 16, 80]
          : [1, 30, 80];
  if (raw.length < minCount || raw.length > maxCount) return undefined;
  const seen = new Set<string>();
  const out: ReplyOption[] = [];
  for (const item of raw) {
    let label: string | undefined;
    let hint: string | undefined;
    if (typeof item === "string") {
      label = safeInlineText(item, labelMax);
    } else if (kind === "choice" && isPlainRecord(item) && hasOnlyKeys(item, ["label", "hint"])) {
      label = safeInlineText(item.label, labelMax);
      if (item.hint !== undefined) {
        hint = safeInlineText(item.hint, 140);
        if (!hint || sensitive(hint)) return undefined;
      }
    } else {
      return undefined;
    }
    if (!label || sensitive(label)) return undefined;
    const folded = label.toLowerCase();
    if (seen.has(folded)) return undefined;
    seen.add(folded);
    out.push({ value: label, label, hint });
  }
  return out;
}

function parseDefaultValue(field: Omit<ReplyFormField, "value">, raw: unknown): ReplyFieldValue | undefined {
  if (raw === undefined || raw === null) return undefined;
  switch (field.kind) {
    case "checkbox":
      return typeof raw === "boolean" ? raw : undefined;
    case "multi_select": {
      if (!Array.isArray(raw)) return undefined;
      const allowed = new Set(field.options.map((o) => o.value));
      const picked: string[] = [];
      for (const item of raw) {
        if (typeof item !== "string" || !allowed.has(item) || picked.includes(item)) return undefined;
        picked.push(item);
      }
      return picked;
    }
    case "select":
    case "segmented":
    case "choice": {
      if (typeof raw !== "string") return undefined;
      if (raw === "") return "";
      return field.options.some((o) => o.value === raw) ? raw : undefined;
    }
    case "number": {
      const text = typeof raw === "number" ? String(raw) : typeof raw === "string" ? raw.trim() : undefined;
      if (text === undefined) return undefined;
      if (text === "") return "";
      const n = parseStrictNumber(text);
      if (n === null) return undefined;
      if (field.min !== undefined && n < field.min) return undefined;
      if (field.max !== undefined && n > field.max) return undefined;
      return text;
    }
    case "date": {
      if (typeof raw !== "string") return undefined;
      if (raw === "") return "";
      return isCalendarDate(raw) ? raw : undefined;
    }
    case "email": {
      if (typeof raw !== "string") return undefined;
      const trimmed = raw.trim();
      if (!trimmed) return "";
      if (UNSAFE_INLINE_RE.test(trimmed) || sensitive(trimmed) || !isValidEmail(trimmed)) return undefined;
      return trimmed;
    }
    case "phone": {
      if (typeof raw !== "string") return undefined;
      const trimmed = raw.trim();
      if (!trimmed) return "";
      if (UNSAFE_INLINE_RE.test(trimmed) || sensitive(trimmed) || !isValidPhone(trimmed)) return undefined;
      return trimmed;
    }
    case "long_text": {
      const text = safeMultilineText(raw, 1500, true);
      if (text === undefined || sensitive(text)) return undefined;
      return text;
    }
    case "text": {
      if (typeof raw !== "string") return undefined;
      if (raw === "") return "";
      const text = safeInlineText(raw, 400);
      if (!text || sensitive(text)) return undefined;
      return text;
    }
  }
}

const FORM_KEYS = ["title", "description", "fields"] as const;
const FIELD_KEYS = [
  "id",
  "label",
  "kind",
  "required",
  "value",
  "placeholder",
  "hint",
  "options",
  "min",
  "max",
  "unit",
] as const;

/** Parse a fenced ```form block into an inert, validated multi-field reply form spec.
 * Never accepts operations, URLs, scripts, HTML or secret fields. */
export function parseReplyForm(source: string): ReplyFormSpec | undefined {
  const raw = parseJson(source, MAX_FORM_JSON);
  if (!isPlainRecord(raw) || !hasOnlyKeys(raw, FORM_KEYS)) return undefined;
  const title = safeInlineText(raw.title, 96);
  if (!title || sensitive(title)) return undefined;
  let description: string | undefined;
  if (raw.description !== undefined) {
    description = safeInlineText(raw.description, 240);
    if (!description || sensitive(description)) return undefined;
  }
  if (!Array.isArray(raw.fields) || raw.fields.length < 1 || raw.fields.length > 16) return undefined;

  const seenIds = new Set<string>();
  const fields: ReplyFormField[] = [];
  for (const item of raw.fields) {
    if (!isPlainRecord(item) || !hasOnlyKeys(item, FIELD_KEYS)) return undefined;
    const id = safeIdentifier(item.id);
    if (!id) return undefined;
    const idKey = id.toLowerCase();
    if (seenIds.has(idKey)) return undefined;
    seenIds.add(idKey);

    const label = safeInlineText(item.label, 80);
    if (!label || sensitive(label)) return undefined;
    if (typeof item.kind !== "string" || !FIELD_KINDS.has(item.kind)) return undefined;
    const kind = item.kind as ReplyFieldKind;
    if (item.required !== undefined && typeof item.required !== "boolean") return undefined;
    const required = item.required === true;

    let hint: string | undefined;
    if (item.hint !== undefined) {
      hint = safeInlineText(item.hint, 160);
      if (!hint || sensitive(hint)) return undefined;
    }
    let placeholder: string | undefined;
    if (item.placeholder !== undefined) {
      if (!["text", "long_text", "number", "email", "phone"].includes(kind)) return undefined;
      placeholder = safeInlineText(item.placeholder, 80);
      if (!placeholder || sensitive(placeholder)) return undefined;
    }

    const expectsOptions = ["select", "segmented", "choice", "multi_select"].includes(kind);
    let options: ReplyOption[] = [];
    if (expectsOptions) {
      const parsed = parseOptions(kind, item.options);
      if (!parsed) return undefined;
      options = parsed;
    } else if (item.options !== undefined) {
      return undefined;
    }

    let min: number | undefined;
    let max: number | undefined;
    let unit: string | undefined;
    if (item.min !== undefined || item.max !== undefined || item.unit !== undefined) {
      if (kind !== "number") return undefined;
      if (item.min !== undefined) {
        if (typeof item.min !== "number" || !Number.isFinite(item.min) || Math.abs(item.min) > MAX_NUMBER_ABS)
          return undefined;
        min = item.min;
      }
      if (item.max !== undefined) {
        if (typeof item.max !== "number" || !Number.isFinite(item.max) || Math.abs(item.max) > MAX_NUMBER_ABS)
          return undefined;
        max = item.max;
      }
      if (min !== undefined && max !== undefined && min > max) return undefined;
      if (item.unit !== undefined) {
        unit = safeInlineText(item.unit, 24);
        if (!unit || sensitive(unit)) return undefined;
      }
    }

    const base: Omit<ReplyFormField, "value"> = {
      id,
      label,
      kind,
      required,
      hint,
      placeholder,
      options,
      min,
      max,
      unit,
    };
    let value: ReplyFieldValue | undefined;
    if (item.value !== undefined && item.value !== null) {
      value = parseDefaultValue(base, item.value);
      if (value === undefined) return undefined;
    }
    fields.push({ ...base, value });
  }
  return { title, description, fields };
}

export function initialFormValues(spec: ReplyFormSpec): ReplyFormValues {
  return Object.fromEntries(
    spec.fields.map((field) => {
      if (field.kind === "checkbox") return [field.id, field.value === true];
      if (field.kind === "multi_select")
        return [field.id, Array.isArray(field.value) ? [...field.value] : []];
      return [field.id, typeof field.value === "string" ? field.value : ""];
    }),
  );
}

function sameValue(a: ReplyFieldValue | undefined, b: ReplyFieldValue | undefined): boolean {
  if (Array.isArray(a) && Array.isArray(b)) return a.length === b.length && a.every((v, i) => v === b[i]);
  return a === b;
}

export function changedFormCount(spec: ReplyFormSpec, values: ReplyFormValues): number {
  const initial = initialFormValues(spec);
  return spec.fields.filter((f) => !sameValue(values[f.id], initial[f.id])).length;
}

export function validateReplyForm(spec: ReplyFormSpec, values: ReplyFormValues): Record<string, string> {
  const errors: Record<string, string> = {};
  for (const field of spec.fields) {
    const val = values[field.id];
    switch (field.kind) {
      case "checkbox": {
        if (field.required && val !== true) errors[field.id] = t("Confirm {field}.", { field: field.label });
        break;
      }
      case "multi_select": {
        const list = Array.isArray(val) ? val : [];
        const allowed = new Set(field.options.map((o) => o.value));
        if (list.some((x) => !allowed.has(x))) {
          errors[field.id] = t("Choose from the listed options for {field}.", { field: field.label });
        } else if (field.required && list.length === 0) {
          errors[field.id] = t("Choose at least one option for {field}.", { field: field.label });
        }
        break;
      }
      case "select":
      case "segmented":
      case "choice": {
        const text = typeof val === "string" ? val : "";
        if (!text) {
          if (field.required) errors[field.id] = t("Choose an option for {field}.", { field: field.label });
        } else if (!field.options.some((o) => o.value === text)) {
          errors[field.id] = t("Choose from the listed options for {field}.", { field: field.label });
        }
        break;
      }
      case "number": {
        const text = typeof val === "string" ? val.trim() : "";
        if (!text) {
          if (field.required) errors[field.id] = t("{field} is needed.", { field: field.label });
        } else {
          const n = parseStrictNumber(text);
          if (n === null) {
            errors[field.id] = t("Enter a valid number for {field}.", { field: field.label });
          } else if (field.min !== undefined && field.max !== undefined && (n < field.min || n > field.max)) {
            errors[field.id] = t("Enter a number between {min} and {max}.", {
              min: field.min,
              max: field.max,
            });
          } else if (field.min !== undefined && n < field.min) {
            errors[field.id] = t("Enter a number of at least {min}.", { min: field.min });
          } else if (field.max !== undefined && n > field.max) {
            errors[field.id] = t("Enter a number up to {max}.", { max: field.max });
          }
        }
        break;
      }
      case "date": {
        const text = typeof val === "string" ? val.trim() : "";
        if (!text) {
          if (field.required) errors[field.id] = t("{field} is needed.", { field: field.label });
        } else if (!isCalendarDate(text)) {
          errors[field.id] = t("Enter a valid date for {field}.", { field: field.label });
        }
        break;
      }
      case "email": {
        const text = typeof val === "string" ? val.trim() : "";
        if (!text) {
          if (field.required) errors[field.id] = t("{field} is needed.", { field: field.label });
        } else if (hasSecretValue(text)) {
          errors[field.id] = t("Remove private keys, tokens or passwords from {field}.", {
            field: field.label,
          });
        } else if (!isValidEmail(text)) {
          errors[field.id] = t("Enter a valid email address for {field}.", { field: field.label });
        }
        break;
      }
      case "phone": {
        const text = typeof val === "string" ? val.trim() : "";
        if (!text) {
          if (field.required) errors[field.id] = t("{field} is needed.", { field: field.label });
        } else if (hasSecretValue(text)) {
          errors[field.id] = t("Remove private keys, tokens or passwords from {field}.", {
            field: field.label,
          });
        } else if (!isValidPhone(text)) {
          errors[field.id] = t("Enter a valid phone number for {field}.", { field: field.label });
        }
        break;
      }
      case "long_text":
      case "text": {
        const text = typeof val === "string" ? val.trim() : "";
        if (!text) {
          if (field.required) errors[field.id] = t("{field} is needed.", { field: field.label });
        } else if (hasSecretValue(text)) {
          errors[field.id] = t("Remove private keys, tokens or passwords from {field}.", {
            field: field.label,
          });
        }
        break;
      }
    }
  }
  return errors;
}

const cleanLine = (value: string) => value.replace(/[\r\n\u2028\u2029]+/g, " ").trim();

export function formatReplyFormQuote(spec: ReplyFormSpec, values: ReplyFormValues): string {
  const lines = [cleanLine(spec.title)];
  for (const field of spec.fields) {
    const val = values[field.id];
    if (field.kind === "checkbox") {
      lines.push(`${field.label}: ${val === true ? t("Yes") : t("No")}`);
      continue;
    }
    if (field.kind === "multi_select") {
      const list = Array.isArray(val)
        ? val
            .filter((item) => !hasSecretValue(item))
            .map(cleanLine)
            .filter(Boolean)
        : [];
      if (list.length) lines.push(`${field.label}: ${list.join(", ")}`);
      continue;
    }
    const text = typeof val === "string" ? val.trim() : "";
    if (!text || hasSecretValue(text)) continue;
    if (field.kind === "number" && field.unit) {
      lines.push(`${field.label}: ${cleanLine(text)} ${field.unit}`);
    } else if (field.kind === "long_text") {
      const normalized = text
        .replace(/\r\n?/g, "\n")
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean)
        .join(" / ");
      if (normalized) lines.push(`${field.label}: ${normalized}`);
    } else {
      lines.push(`${field.label}: ${cleanLine(text)}`);
    }
  }
  return lines.join("\n");
}

const TABLE_KEYS = ["title", "description", "selection", "filterBy", "columns", "rows"] as const;
const COLUMN_KEYS = ["key", "label", "numeric"] as const;

function parseCell(raw: unknown): ReplyCell | undefined {
  if (raw === null || raw === undefined) return null;
  if (typeof raw === "boolean") return raw;
  if (typeof raw === "number") {
    return Number.isFinite(raw) && Math.abs(raw) <= Number.MAX_SAFE_INTEGER ? raw : undefined;
  }
  if (typeof raw === "string") {
    return safeMultilineText(raw, 300, true);
  }
  if (
    isPlainRecord(raw) &&
    hasOnlyKeys(raw, ["minor", "currency"]) &&
    isMoney(raw) &&
    CURRENCIES.has(raw.currency)
  ) {
    return { minor: raw.minor, currency: raw.currency };
  }
  return undefined;
}

/** Parse a fenced ```table block into a validated, filterable, selectable data block.
 * Every cell belongs to a declared column; extra hidden fields reject the block. */
export function parseReplyTable(source: string): ReplyTableSpec | undefined {
  const raw = parseJson(source, MAX_TABLE_JSON);
  if (!isPlainRecord(raw) || !hasOnlyKeys(raw, TABLE_KEYS)) return undefined;
  const title = safeInlineText(raw.title, 96);
  if (!title || sensitive(title)) return undefined;
  let description: string | undefined;
  if (raw.description !== undefined) {
    description = safeInlineText(raw.description, 240);
    if (!description || sensitive(description)) return undefined;
  }
  const selection =
    raw.selection === undefined
      ? "multiple"
      : raw.selection === "multiple" || raw.selection === "single"
        ? raw.selection
        : undefined;
  if (!selection) return undefined;
  if (!Array.isArray(raw.columns) || raw.columns.length < 1 || raw.columns.length > 10) return undefined;
  if (!Array.isArray(raw.rows) || raw.rows.length < 1 || raw.rows.length > 100) return undefined;

  const seenKeys = new Set<string>();
  const seenLabels = new Set<string>();
  const columns: ReplyTableColumn[] = [];
  for (const col of raw.columns) {
    if (!isPlainRecord(col) || !hasOnlyKeys(col, COLUMN_KEYS)) return undefined;
    const key = safeIdentifier(col.key);
    const label = safeInlineText(col.label, 64);
    if (!key || !label || sensitive(label)) return undefined;
    if (col.numeric !== undefined && typeof col.numeric !== "boolean") return undefined;
    const lk = key.toLowerCase();
    const ll = label.toLowerCase();
    if (seenKeys.has(lk) || seenLabels.has(ll)) return undefined;
    seenKeys.add(lk);
    seenLabels.add(ll);
    columns.push({ key, label, numeric: col.numeric === true });
  }

  const allowedRowKeys = columns.map((c) => c.key);
  const rows: Record<string, ReplyCell>[] = [];
  for (const item of raw.rows) {
    if (!isPlainRecord(item) || !hasOnlyKeys(item, allowedRowKeys)) return undefined;
    const row: Record<string, ReplyCell> = {};
    for (const col of columns) {
      const value = Object.hasOwn(item, col.key) ? parseCell(item[col.key]) : null;
      if (value === undefined) return undefined;
      row[col.key] = value;
    }
    rows.push(row);
  }

  let filterBy: string | undefined;
  if (raw.filterBy !== undefined) {
    if (typeof raw.filterBy !== "string") return undefined;
    const target = columns.find((c) => c.key === raw.filterBy && !c.numeric);
    if (!target) return undefined;
    const categories = tableFilterValues(rows, target.key);
    if (categories.length < 2 || categories.length > 8) return undefined;
    filterBy = target.key;
  }

  return { title, description, selection, filterBy, columns, rows };
}

export function tableFilterValues(rows: Record<string, ReplyCell>[], key: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const row of rows) {
    const value = row[key];
    if (typeof value !== "string") continue;
    const trimmed = value.trim();
    if (!trimmed || trimmed.length > 48 || seen.has(trimmed)) continue;
    seen.add(trimmed);
    out.push(trimmed);
  }
  return out;
}

export function toDataViewTable(spec: ReplyTableSpec) {
  return {
    type: "table" as const,
    columns: spec.columns,
    rows: spec.rows,
  };
}

export function formatReplyTableQuote(
  spec: ReplyTableSpec,
  rows: { cells: ReplyCell[]; text: string[] }[],
  note?: string,
): string {
  const headers = spec.columns.map((c) => cleanLine(c.label));
  const lines = [
    cleanLine(spec.title),
    headers.join(" | "),
    ...rows.map((r) => r.text.map((cell, i) => cleanLine(cell || show(r.cells[i]))).join(" | ")),
  ];
  const cleanedNote = note ? cleanLine(note) : "";
  if (cleanedNote && !hasSecretValue(cleanedNote)) lines.push(`${t("Note")}: ${cleanedNote}`);
  return lines.join("\n");
}
