import type { McpFormField } from "@/contracts";

// The extra fields are optional on the wire so an older engine still works.
export type QuestionField = Omit<McpFormField, "kind"> & {
  kind: McpFormField["kind"] | "multi_choice";
  choice_titles?: Record<string, string>;
  default_value?: unknown;
};
export type DraftValue = string | string[];
type Answer = string | number | boolean | string[];
export type Answers = Record<string, Answer>;

export function choiceTitle(field: QuestionField, value: string) {
  return field.choice_titles && Object.hasOwn(field.choice_titles, value)
    ? `${field.choice_titles[value]} (${value})`
    : value;
}

export function fieldTitle(field: QuestionField) {
  return field.title === field.name ? field.name : `${field.title} (${field.name})`;
}

export function initialDraft(fields: QuestionField[]) {
  const draft = new Map<string, DraftValue>();
  for (const field of fields) {
    const value = field.default_value;
    if (Array.isArray(value) && value.every((item) => typeof item === "string")) {
      draft.set(field.name, value.slice());
    } else if (typeof value === "boolean") {
      draft.set(field.name, value ? "yes" : "no");
    } else if (typeof value === "string" || typeof value === "number") {
      draft.set(field.name, String(value));
    } else if (field.kind === "multi_choice" && field.required && (field.min ?? 0) === 0) {
      draft.set(field.name, []);
    }
  }
  return draft;
}

export function collectAnswers(fields: QuestionField[], draft: ReadonlyMap<string, DraftValue>) {
  const values: Answers = Object.create(null);
  for (const field of fields) {
    const raw = draft.get(field.name);
    if (raw === undefined || (typeof raw === "string" && !raw.trim())) {
      if (field.required) return;
      continue;
    }
    const value = readAnswer(field, raw);
    if (value === undefined) return;
    values[field.name] = value;
  }
  return values;
}

function readAnswer(field: QuestionField, raw: DraftValue): Answer | undefined {
  const within = (n: number) =>
    (field.min == null || n >= field.min) && (field.max == null || n <= field.max);
  if (field.kind === "multi_choice") {
    if (
      Array.isArray(raw) &&
      within(raw.length) &&
      new Set(raw).size === raw.length &&
      raw.every((choice) => field.choices.includes(choice))
    )
      return raw.slice();
    return;
  }
  if (typeof raw !== "string") return;
  if (field.kind === "choice") return field.choices.includes(raw) ? raw : undefined;
  if (field.kind === "boolean") {
    if (raw === "yes" || raw === "no") return raw === "yes";
    return;
  }
  if (field.kind === "text") return within(Array.from(raw).length) ? raw : undefined;
  const number = Number(raw);
  if (
    Number.isFinite(number) &&
    Math.abs(number) <= Number.MAX_SAFE_INTEGER &&
    within(number) &&
    (field.kind === "number" || Number.isInteger(number))
  )
    return number;
}
