import type { ToolField, WorkflowProblem } from "@/contracts";

type Schema = Record<string, unknown>;
type Scalar = string | number | boolean | null;
type Kind = "string" | "integer" | "number" | "boolean" | "object" | "array" | "json";

export type InputShape = {
  kind: Kind;
  nullable?: boolean;
  choices?: Scalar[];
  fields?: InputField[];
  item?: unknown;
};
export type InputField = {
  name: string;
  label: string;
  required: boolean;
  about?: string;
  schema: unknown;
  options?: { value: Scalar; label: string; hint?: string }[];
  omitted?: string;
  unlisted?: string;
};

export function inputObject(value: unknown): Schema | undefined {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Schema) : undefined;
}

function reference(root: unknown, ref: string): unknown {
  if (ref === "#") return root;
  if (!ref.startsWith("#/")) return undefined;
  return ref
    .slice(2)
    .split("/")
    .reduce<unknown>((value, part) => {
      const key = part.replaceAll("~1", "/").replaceAll("~0", "~");
      const object = inputObject(value);
      return object && Object.hasOwn(object, key) ? object[key] : undefined;
    }, root);
}

function branches(root: unknown, schema: unknown, depth = 0, budget = { left: 128 }): unknown[] {
  const s = inputObject(schema);
  if (!s || depth >= 12 || --budget.left <= 0) return [true];
  if (typeof s.$ref === "string") return branches(root, reference(root, s.$ref), depth + 1, budget);
  const union = s.anyOf ?? s.oneOf;
  return Array.isArray(union) && union.length > 0 && union.length < budget.left
    ? union.flatMap((child) => branches(root, child, depth + 1, budget))
    : [s];
}

const title = (name: string) => {
  const text = name.replace(/[_-]/g, " ");
  return text.charAt(0).toUpperCase() + text.slice(1);
};

function properties(s: Schema): InputField[] {
  const required: unknown[] = Array.isArray(s.required) ? s.required : [];
  return Object.entries(inputObject(s.properties) ?? {}).map(([name, schema]) => {
    const child = inputObject(schema);
    return {
      name,
      label: typeof child?.title === "string" ? child.title : title(name),
      required: required.includes(name),
      about: typeof child?.description === "string" ? child.description : undefined,
      schema,
    };
  });
}

export function toolInputFields(root: unknown, fields: ToolField[], input: Schema): InputField[] {
  const declared = new Map<string, unknown[]>();
  for (const branch of branches(root, root)) {
    for (const field of properties(inputObject(branch) ?? {})) {
      const found = declared.get(field.name) ?? [];
      declared.set(field.name, [...found, field.schema]);
    }
  }
  const named = new Set(fields.map((field) => field.name));
  return [
    ...fields.map((field) => {
      const schemas = declared.get(field.name);
      return {
        name: field.name,
        label: field.label,
        required: field.required,
        about: field.about ?? undefined,
        schema: schemas && schemas.length > 1 ? { anyOf: schemas } : schemas?.[0],
      };
    }),
    ...Object.keys(input)
      .filter((name) => !named.has(name) && !(name === "key" && declared.has(name)))
      .map(inputField),
  ];
}

export function inputField(name: string): InputField {
  return { name, label: title(name), required: false, schema: true };
}

function choices(s: Schema): Scalar[] | undefined {
  if (s.type === "null") return [null];
  const options = Array.isArray(s.enum) ? s.enum : Object.hasOwn(s, "const") ? [s.const] : undefined;
  if (!options?.length || options.length > 40) return undefined;
  if (!options.every((value) => value === null || ["string", "number", "boolean"].includes(typeof value)))
    return undefined;
  return options as Scalar[];
}

export function inputShape(root: unknown, schema: unknown): InputShape {
  const variants = branches(root, schema).map((s) => inputObject(s) ?? {});
  const nonNull = variants.filter((s) => s.type !== "null" && s.const !== null);
  const s = nonNull[0];
  if (!s) return { kind: "json", choices: [null] };
  const allChoices = variants.map(choices);
  const options = allChoices.every((c) => c !== undefined)
    ? [...new Set(allChoices.flatMap((c) => c ?? []))]
    : undefined;
  const types = new Set(variants.flatMap((s) => (s.type ? s.type : s.const === null ? "null" : [])));
  const nullable = types.delete("null") || s.nullable === true;
  const type = types.size === 1 ? [...types][0] : undefined;
  if (options) return { kind: "json", choices: options };
  if (nonNull.length !== 1 || s.allOf !== undefined) return { kind: "json" };
  if ((type === "object" || types.size === 0) && inputObject(s.properties))
    return { kind: "object", nullable, fields: properties(s) };
  if (type === "array" && s.prefixItems === undefined && !Array.isArray(s.items))
    return { kind: "array", nullable, item: s.items };
  if (type === "boolean")
    return { kind: type, nullable, choices: nullable ? [true, false, null] : [true, false] };
  if (type === "string" || type === "number" || type === "integer") return { kind: type, nullable };
  return { kind: "json" };
}

/** Reported paths use dots, including between list items and their indexes. */
export function closestInput(path: string, fields: Iterable<string>): string | undefined {
  let closest: string | undefined;
  for (const field of fields) {
    if (
      (path === field || path.startsWith(`${field}.`)) &&
      (closest === undefined || field.length > closest.length)
    )
      closest = field;
  }
  return closest;
}

export function inputProblems(problems: WorkflowProblem[], paths: string[]) {
  const byPath = new Map<string, WorkflowProblem[]>();
  const rest: WorkflowProblem[] = [];
  for (const problem of problems) {
    const field = problem.field && closestInput(problem.field, paths);
    if (!field) rest.push(problem);
    else {
      const list = byPath.get(field) ?? [];
      list.push(problem);
      byPath.set(field, list);
    }
  }
  return { byPath, rest };
}

export const valueReference = (path: string) => `{{ ${path} }}`;
export const isFormula = (text: string) => /^\s*\{\{[\s\S]*\}\}\s*$/.test(text);

export function readToolJson(text: string): { value: unknown } | undefined {
  if (isFormula(text)) return { value: text };
  try {
    return {
      value: JSON.parse(text, (_, value: unknown) => {
        if (typeof value === "number" && !Number.isFinite(value)) throw new RangeError();
        return value;
      }) as unknown,
    };
  } catch {
    return undefined;
  }
}

export function numberInput(text: string, kind: "integer" | "number") {
  const trimmed = text.trim();
  if (!/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(trimmed)) return text;
  const value = Number(trimmed);
  return kind === "integer"
    ? /^[+-]?\d+$/.test(trimmed) && Number.isSafeInteger(value)
      ? value
      : text
    : Number.isFinite(value)
      ? value
      : text;
}
