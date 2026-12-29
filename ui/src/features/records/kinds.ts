/** What a kind of record is made of, and which of it a person can type, filter and see. */
import type { FieldDef, Filter, FilterOp, Money, Object as Obj, TypeDef } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { LEAD_STATES, WORDS, leadSource } from "../customers/words";
import { type StateWords, money } from "@/kit";

/** Kept for the screen itself: saved views are records, but nobody browses them as records. */
const HIDDEN = new Set(["saved_view"]);

export function useKinds() {
  const q = useOp("objects.types", {}, { topics: ["objects", "object_types"] });
  const kinds = (q.data ?? [])
    .filter((k) => !HIDDEN.has(k.name))
    .sort((a, b) => a.title.localeCompare(b.title));
  return { ...q, kinds };
}

const TYPED = new Set([
  "text",
  "long_text",
  "integer",
  "number",
  "boolean",
  "select",
  "multi_select",
  "email",
  "phone",
  "url",
  "money",
  "date",
  "relation",
]);
/** A field a person can fill in by hand. Totals kept by a module and links to many are left to their own places. */
export const typed = (f: FieldDef) =>
  !f.removed &&
  TYPED.has(f.kind) &&
  !f.written_by &&
  !(f.kind === "relation" && (f.cardinality === "many" || !f.to?.length));

/** The fields shown as columns: what matters first, then the short ones, and never long text. */
export function columns(k: TypeDef): FieldDef[] {
  const shown = k.fields.filter(
    (f) =>
      !f.removed && f.key !== k.title_field && !["long_text", "json", "file", "computed"].includes(f.kind),
  );
  return [
    ...shown.filter((f) => f.important || f.required),
    ...shown.filter((f) => !f.important && !f.required),
  ].slice(0, 6);
}

export const KIND_WORDS: Record<string, () => string> = {
  text: () => t("Short text"),
  long_text: () => t("Long text"),
  integer: () => t("Whole number"),
  number: () => t("Number"),
  boolean: () => t("Yes or no"),
  select: () => t("One choice from a list"),
  multi_select: () => t("Several choices from a list"),
  email: () => t("Email address"),
  phone: () => t("Phone number"),
  url: () => t("Web address"),
  money: () => t("Amount of money"),
  date: () => t("Date"),
};
/** What a person may pick when adding a field. The rest are made by Chausar itself. */
export const NEW_FIELD_KINDS = Object.keys(KIND_WORDS);

export const OP_WORDS: Record<FilterOp, () => string> = {
  eq: () => t("is"),
  ne: () => t("is not"),
  gt: () => t("is more than"),
  gte: () => t("is at least"),
  lt: () => t("is less than"),
  lte: () => t("is at most"),
  in: () => t("is one of"),
  contains: () => t("contains"),
  empty: () => t("is empty"),
  not_empty: () => t("has a value"),
  within_days: () => t("is within"),
};

/** The ways of comparing that make sense for a kind of field. */
export function opsFor(kind: string): FilterOp[] {
  switch (kind) {
    case "text":
    case "long_text":
    case "email":
    case "phone":
    case "url":
      return ["contains", "eq", "ne", "empty", "not_empty"];
    case "select":
      return ["eq", "ne", "empty", "not_empty"];
    case "multi_select":
      return ["contains", "empty", "not_empty"];
    case "integer":
    case "number":
    case "money":
      return ["eq", "gt", "lt", "gte", "lte", "empty", "not_empty"];
    case "date":
      return ["eq", "gt", "lt", "within_days", "empty", "not_empty"];
    case "boolean":
      return ["eq"];
    case "state":
      return ["eq", "ne"];
    default:
      return ["empty", "not_empty"];
  }
}

export const needsValue = (op: FilterOp) => op !== "empty" && op !== "not_empty";

/** What an applied filter says, in words, for its chip. */
export function sayFilter(k: TypeDef, f: Filter): string {
  const entry = k.fields.find((x) => x.key === f.field);
  const field = f.field === "state" ? t("State") : entry ? fieldName(k, entry) : f.field;
  const op = OP_WORDS[f.op]();
  if (!needsValue(f.op)) return `${field} ${op}`;
  const v = f.value;
  let shown: string;
  if (f.op === "within_days" && v && typeof v === "object") {
    const o = v as { past?: number; next?: number };
    shown =
      o.next !== undefined
        ? t("the next {n} days", { n: o.next })
        : t("the last {n} days", { n: o.past ?? 0 });
  } else if (v && typeof v === "object" && "minor" in v) shown = money(v as Money);
  else if (f.field === "state") shown = stateTitle(k, String(v));
  else if (k.name === "lead" && f.field === "source") shown = leadSource(v);
  else if (typeof v === "boolean") shown = v ? t("Yes") : t("No");
  else if (k.fields.find((x) => x.key === f.field)?.kind === "select")
    shown = String(v).charAt(0).toUpperCase() + String(v).slice(1).replaceAll("_", " ");
  else shown = String(v);
  return `${field} ${op} ${shown}`;
}

export const placeOf = (o: Pick<Obj, "type" | "id">) =>
  o.type === "invoice" || o.type === "customer"
    ? o.type
    : ["offer", "order", "recurring_plan", "expense", "payment"].includes(o.type)
      ? "doc"
      : "entry";

/** The words for a kind's states, from its own list. */
export function stateWords(k: TypeDef): StateWords {
  const words: StateWords = {};
  for (const state of k.states?.states ?? []) words[state.name] = ["quiet", stateName(state)];
  if (k.name === "lead") return { ...words, ...LEAD_STATES };
  if (k.name === "customer") return { ...words, ...WORDS };
  return words;
}

export function fieldName(k: TypeDef, f: FieldDef) {
  return (k.name === "lead" || k.name === "customer") && (!f.origin || f.origin === "builtin")
    ? t(f.title)
    : f.title;
}

export function stateTitle(k: TypeDef, value: string) {
  const words: StateWords = k.name === "lead" ? LEAD_STATES : k.name === "customer" ? WORDS : {};
  const known = Object.hasOwn(words, value) ? words[value] : undefined;
  return known ? t(known[1]) : (k.states?.states.find((s) => s.name === value)?.title ?? value);
}

/** A built-in state's title is a sentence about it ("Just arrived."), so its name reads better as a label. */
export const stateName = (s: { name: string; title: string }) =>
  s.title.endsWith(".") ? s.name.charAt(0).toUpperCase() + s.name.slice(1).replaceAll("_", " ") : s.title;

const vowel = /^[aeiou]/i;
/** "Add a lead" and "Add an invoice": the kind's own name decides the article. */
export const addWords = (k: TypeDef) =>
  k.name === "customer"
    ? t("Add a customer")
    : k.name === "lead"
      ? t("Add a lead")
      : vowel.test(k.title)
        ? t("Add an {kind}", { kind: k.title.toLowerCase() })
        : t("Add a {kind}", { kind: k.title.toLowerCase() });
