import { Trash2 } from "lucide-react";
import { type ReactNode, useId, useRef, useState } from "react";
import type { WorkflowProblem } from "@/contracts";
import { t } from "@/i18n";
import { Button, Field, IconButton, Select, Textarea } from "@/kit";
import {
  type InputField,
  inputField,
  inputObject,
  inputProblems,
  inputShape,
  isFormula,
  numberInput,
  readToolJson,
  valueReference,
} from "./tool-input-shape";
import { ValueField, ValuePicker } from "./values";

export type ToolDrafts = Map<string, { base: unknown; text: string }>;
type Props = {
  root: unknown;
  field: InputField;
  value: unknown;
  path: string;
  problems: WorkflowProblem[];
  drafts: ToolDrafts;
  depth?: number;
  onChange: (value: unknown, path: string) => void;
};

const LONG = /^(body|text|prompt|instructions|description|content|note|message|html|markdown|outcome)$/;

export function ToolIssues({ issues, at }: { issues: WorkflowProblem[]; at: string }) {
  if (!issues.length) return null;
  return (
    <span className="flex flex-col gap-1 text-sm wrap-anywhere">
      {issues.map((p, i) => (
        <span key={i} className={p.severity === "error" ? "text-fail" : "text-fg2"}>
          {p.field && p.field !== at && <code className="mr-1">{p.field}</code>}
          {p.message} {p.fix}
        </span>
      ))}
    </span>
  );
}

export function TypedToolInput({ root, field, value, path, problems, drafts, depth = 0, onChange }: Props) {
  const shape = inputShape(root, field.schema);
  const [mode, setMode] = useState({ raw: false });
  const editedNumber = useRef(false);
  const labelId = useId();
  const issuesId = useId();
  const put = (next: unknown) => onChange(next, path);
  const object = inputObject(value);
  const list = Array.isArray(value) ? value : undefined;
  const options = shape.choices?.map((choice) => ({
    value: JSON.stringify(choice),
    label:
      choice === null
        ? t("Null")
        : typeof choice === "boolean"
          ? t(choice ? "Yes" : "No")
          : String(choice) || t("Empty text"),
  }));
  const encoded = JSON.stringify(value);
  const selected = options?.find((option) => option.value === encoded)?.value;
  const scalar = shape.kind === "string" || shape.kind === "integer" || shape.kind === "number";
  const group = shape.kind === "object" && (value === undefined || object !== undefined);
  const array = shape.kind === "array" && (value === undefined || list !== undefined);
  const structured = depth < 8 && (group || array);
  const choice = options && !(typeof value === "string" && isFormula(value));
  const text = scalar && (value === undefined || typeof value === "string" || typeof value === "number");
  const typed = structured || choice || text;
  const pending = drafts.get(path);
  const hasDraft = pending !== undefined && Object.is(pending.base, value);
  const useRaw = mode.raw || !typed || hasDraft;
  const children: InputField[] = useRaw
    ? []
    : structured && group
      ? [
          ...(shape.fields ?? []),
          ...Object.keys(object ?? {})
            .filter((name) => !shape.fields?.some((f) => f.name === name))
            .map(inputField),
        ]
      : structured && array
        ? (list ?? []).map((_, index) => ({
            name: String(index),
            label: t("Item {n}", { n: index + 1 }),
            required: true,
            schema: shape.item,
          }))
        : [];
  const { byPath, rest } = inputProblems(
    problems,
    children.map((child) => `${path}.${child.name}`),
  );
  const errors = rest.filter((p) => p.severity === "error");
  const warnings = rest.filter((p) => p.severity === "warning");
  const error = errors.length > 0 ? <ToolIssues issues={errors} at={path} /> : undefined;
  const typeNote = shape.choices
    ? undefined
    : shape.kind === "integer"
      ? t("Whole number")
      : shape.kind === "number"
        ? t("Number")
        : shape.kind === "array"
          ? t("List")
          : undefined;
  const hint = [field.about, typeNote].filter(Boolean).join(" · ");
  const pick = (expr: string) => {
    drafts.delete(path);
    put(valueReference(expr));
  };
  const clear = () => {
    for (const key of drafts.keys()) if (key === path || key.startsWith(`${path}.`)) drafts.delete(key);
    put(undefined);
  };
  const buttons = (showRaw: boolean) => (
    <div className="flex flex-wrap items-center gap-x-2">
      <ValuePicker onPick={pick} />
      {showRaw && (
        <Button kind="ghost" size="sm" onClick={() => setMode({ raw: true })}>
          {t("Edit as JSON or formula")}
        </Button>
      )}
      {shape.nullable && value !== null && !options && (
        <Button
          kind="ghost"
          size="sm"
          onClick={() => {
            drafts.delete(path);
            put(null);
          }}
        >
          {t("Set to null")}
        </Button>
      )}
    </div>
  );

  let control: ReactNode;
  if (useRaw) {
    control = (
      <>
        <JsonInput
          path={path}
          value={value}
          label={field.label}
          optional={!field.required}
          hint={hint}
          error={error}
          drafts={drafts}
          canReturn={Boolean(typed)}
          onApply={(next) => {
            put(next);
            setMode({ raw: false });
          }}
          onDiscard={() => setMode({ raw: false })}
        />
        {buttons(false)}
      </>
    );
  } else if (choice && options) {
    control = (
      <>
        <Field label={field.label} optional={!field.required} hint={hint} error={error}>
          <Select
            label={field.label}
            value={selected ?? encoded}
            placeholder={t("Not set")}
            options={
              !selected && encoded !== undefined
                ? [{ value: encoded, label: t("Current value ({value})", { value: encoded }) }, ...options]
                : options
            }
            onChange={(v) => put(JSON.parse(v) as unknown)}
          />
        </Field>
        {buttons(true)}
      </>
    );
  } else if (text) {
    const number = shape.kind === "integer" || shape.kind === "number" ? shape.kind : undefined;
    control = (
      <>
        <ValueField
          label={field.label}
          optional={!field.required}
          hint={hint}
          error={error}
          long={!number && LONG.test(field.name)}
          whole={Boolean(number)}
          value={value}
          onChange={(next) => {
            editedNumber.current = Boolean(number);
            put(next);
          }}
          onDone={(typed) => {
            if (!number || !editedNumber.current) return;
            editedNumber.current = false;
            const parsed = numberInput(typed, number);
            if (typeof parsed === "number" && parsed !== value) put(parsed);
          }}
        />
        {shape.nullable && (
          <Button kind="ghost" size="sm" className="self-start" onClick={() => put(null)}>
            {t("Set to null")}
          </Button>
        )}
      </>
    );
  } else {
    control = (
      <>
        <span id={labelId} className="font-medium">
          {field.label}
          {!field.required && <span className="font-normal text-mute"> {t("(optional)")}</span>}
        </span>
        {hint && <p className="text-sm text-mute">{hint}</p>}
        {error}
        {buttons(true)}
        <div
          role="group"
          aria-labelledby={labelId}
          className="flex min-w-0 flex-col gap-4 border-l border-line pl-3"
        >
          {children.map((child, index) => {
            const childPath = `${path}.${child.name}`;
            return (
              <TypedToolInput
                key={child.name}
                root={root}
                path={childPath}
                field={child}
                value={
                  array
                    ? list?.[index]
                    : object && Object.hasOwn(object, child.name)
                      ? object[child.name]
                      : undefined
                }
                problems={byPath.get(childPath) ?? []}
                drafts={drafts}
                depth={depth + 1}
                onChange={(next, changed) => {
                  if (array && list) {
                    const items = [...list];
                    if (next === undefined) {
                      for (const key of drafts.keys()) if (key.startsWith(`${path}.`)) drafts.delete(key);
                      items.splice(index, 1);
                    } else items[index] = next;
                    onChange(items, changed);
                  } else {
                    const fields = { ...object, [child.name]: next };
                    if (next === undefined) delete fields[child.name];
                    onChange(fields, changed);
                  }
                }}
              />
            );
          })}
          {array ? (
            <Button
              kind="ghost"
              size="sm"
              className="self-start"
              onClick={() => {
                const item = inputShape(root, shape.item);
                put([...(list ?? []), item.kind === "object" ? {} : item.kind === "array" ? [] : ""]);
              }}
            >
              {t("Add item")}
            </Button>
          ) : (
            value === undefined && (
              <Button kind="ghost" size="sm" className="self-start" onClick={() => put({})}>
                {t("Use an empty group")}
              </Button>
            )
          )}
        </div>
      </>
    );
  }
  return (
    <div
      data-workflow-input={path}
      tabIndex={-1}
      aria-label={field.label}
      aria-describedby={warnings.length ? issuesId : undefined}
      aria-invalid={errors.length > 0 || undefined}
      className="relative flex min-w-0 flex-col gap-1.5 rounded-sm pr-8 focus-visible:outline-1 focus-visible:outline-focus"
    >
      {value !== undefined && (
        <span className="absolute right-0 top-0">
          <IconButton
            size="sm"
            icon={Trash2}
            label={t("Clear {field}", { field: field.label })}
            onClick={clear}
          />
        </span>
      )}
      {control}
      {warnings.length > 0 && (
        <div id={issuesId}>
          <ToolIssues issues={warnings} at={path} />
        </div>
      )}
    </div>
  );
}

export function JsonInput({
  path,
  value,
  label,
  optional,
  hint,
  error,
  drafts,
  canReturn,
  onApply,
  onDiscard,
}: {
  path: string;
  value: unknown;
  label: string;
  optional: boolean;
  hint: string;
  error: ReactNode;
  drafts: ToolDrafts;
  canReturn: boolean;
  onApply: (next: unknown) => void;
  onDiscard: () => void;
}) {
  const [, refresh] = useState(0);
  const pending = drafts.get(path);
  const draft = pending && Object.is(pending.base, value) ? pending : undefined;
  const typed =
    draft?.text ??
    (typeof value === "string" && isFormula(value) ? value : (JSON.stringify(value, null, 2) ?? ""));
  const parsed = draft && readToolJson(typed);
  const explain = t("Use JSON or a formula. Apply to add it to the step.");
  return (
    <>
      <Field
        label={label}
        optional={optional}
        hint={[hint, explain].filter(Boolean).join(" · ")}
        error={draft && !parsed ? t("Check the JSON or formula before applying.") : error}
      >
        <Textarea
          value={typed}
          className="font-mono text-sm"
          onChange={(e) => {
            drafts.set(path, { base: value, text: e.target.value });
            refresh((n) => n + 1);
          }}
        />
      </Field>
      {draft && !parsed && error}
      <div className="flex flex-wrap gap-1">
        <Button
          kind="ghost"
          size="sm"
          disabled={!parsed}
          onClick={() => {
            if (!parsed) return;
            drafts.delete(path);
            onApply(parsed.value);
          }}
        >
          {t("Apply input")}
        </Button>
        {(draft || canReturn) && (
          <Button
            kind="ghost"
            size="sm"
            onClick={() => {
              drafts.delete(path);
              onDiscard();
            }}
          >
            {draft ? t("Discard JSON edits") : t("Back to field controls")}
          </Button>
        )}
      </div>
    </>
  );
}
