import { Ellipsis, X } from "lucide-react";
import { type ReactNode, useId, useRef, useState } from "react";
import type { WorkflowProblem } from "@/contracts";
import { t } from "@/i18n";
import { Button, Field, IconButton, Menu, Select, Textarea } from "@/kit";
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
import { sameValue } from "./drafts";
import { ValueField, ValuePicker, useValues } from "./values";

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
  const { name } = useValues();
  const container = useRef<HTMLDivElement>(null);
  const editedNumber = useRef(false);
  const labelId = useId();
  const issuesId = useId();
  const put = (next: unknown) => onChange(next, path);
  const object = inputObject(value);
  const list = Array.isArray(value) ? value : undefined;
  const source =
    typeof value === "string" && isFormula(value)
      ? t("From {source}", { source: name(value.trim().slice(2, -2).trim()) })
      : undefined;
  const options =
    field.options?.map((o) => ({ ...o, value: JSON.stringify(o.value) })) ??
    shape.choices
      ?.filter((v) => v !== null)
      .map((v) => ({
        value: JSON.stringify(v),
        label: typeof v === "boolean" ? t(v ? "Yes" : "No") : String(v) || t("Empty text"),
      }));
  const encoded = JSON.stringify(value);
  // No JSON value encodes to this token, even a string literally containing it.
  const omit = "omit";
  if (options && !field.required) options.unshift({ value: omit, label: field.omitted ?? t("Leave blank") });
  if (options && encoded !== undefined && !options.some((o) => o.value === encoded)) {
    const label =
      source ??
      (value === null
        ? t("Empty value")
        : value === ""
          ? t("Empty text")
          : (field.unlisted ??
            (typeof value === "string" || typeof value === "number"
              ? t("Current value ({value})", { value: String(value) })
              : t("Custom value"))));
    options.unshift({ value: encoded, label });
  }
  const scalar = shape.kind === "string" || shape.kind === "integer" || shape.kind === "number";
  const group = shape.kind === "object" && (value === undefined || object !== undefined);
  const array = shape.kind === "array" && (value === undefined || list !== undefined);
  const structured = depth < 8 && (group || array);
  const text = scalar && (value == null || typeof value === "string" || typeof value === "number");
  const pending = drafts.get(path);
  const hasDraft = pending !== undefined && sameValue(pending.base, value);
  const useRaw = mode.raw || hasDraft;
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
  const hint = [field.about, options ? undefined : typeNote].filter(Boolean).join(" · ");
  function replace(next: unknown) {
    for (const key of drafts.keys()) if (key === path || key.startsWith(`${path}.`)) drafts.delete(key);
    setMode({ raw: false });
    put(next);
  }
  function focusField() {
    const owner = document.activeElement;
    requestAnimationFrame(() => {
      // Removing the action can leave focus on the body. Respect a newer choice of field.
      const active = document.activeElement;
      if (active && active !== owner && active !== document.body) return;
      const el = container.current;
      const input = el?.querySelector<HTMLElement>('[role="textbox"],[role="combobox"],textarea');
      (input?.closest("[data-workflow-input]") === el ? input : el)?.focus();
    });
  }
  const more = t("Advanced options for {field}", { field: field.label });
  const actions = (
    <>
      {value !== undefined && (
        <IconButton
          size="sm"
          icon={X}
          label={t("Clear {field}", { field: field.label })}
          onClick={() => {
            replace(undefined);
            focusField();
          }}
        />
      )}
      <Menu
        label={more}
        trigger={<IconButton size="sm" icon={Ellipsis} label={more} plainTip />}
        items={[
          {
            label: t("Edit as JSON or formula"),
            onSelect: () => {
              setMode({ raw: true });
              focusField();
            },
          },
          (shape.nullable || shape.choices?.includes(null)) &&
            value !== null && {
              label: t("Use an empty value"),
              hint: t("Keep this field with a null value. Clearing removes the field."),
              onSelect: () => replace(null),
            },
          structured &&
            group &&
            value === undefined && { label: t("Use an empty group"), onSelect: () => replace({}) },
        ]}
      />
    </>
  );
  const tools = (
    <span className="ml-auto flex shrink-0 items-center">
      <ValuePicker small onPick={(expr) => replace(valueReference(expr))} />
      {actions}
    </span>
  );
  const heading = (
    <>
      <div className="flex items-center justify-between gap-1">
        <span id={labelId} className="min-w-0 font-medium">
          {field.label}
          {!field.required && <span className="font-normal text-mute"> {t("(optional)")}</span>}
        </span>
        {tools}
      </div>
      {hint && <p className="text-sm text-mute">{hint}</p>}
      {error}
    </>
  );
  let control: ReactNode;
  if (useRaw) {
    control = (
      <JsonInput
        path={path}
        value={value}
        label={field.label}
        optional={!field.required}
        hint={hint}
        error={error}
        drafts={drafts}
        canReturn
        onApply={(next) => {
          replace(next);
          focusField();
        }}
        onDiscard={() => {
          setMode({ raw: false });
          focusField();
        }}
      />
    );
  } else if (options) {
    control = (
      <Field
        label={field.label}
        optional={!field.required}
        hint={hint}
        error={error}
        className="grid! min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center [&>p]:col-span-full"
      >
        {tools}
        <Select
          className="col-span-full"
          label={field.label}
          value={encoded ?? (field.required ? undefined : omit)}
          placeholder={t("Choose")}
          options={options}
          onChange={(v) => replace(v === omit ? undefined : (JSON.parse(v) as unknown))}
        />
      </Field>
    );
  } else if (text) {
    const number = shape.kind === "integer" || shape.kind === "number" ? shape.kind : undefined;
    control = (
      <ValueField
        tools={actions}
        placeholder={value === null ? t("Empty value") : value === "" ? t("Empty text") : undefined}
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
    );
  } else if (!structured) {
    control = (
      <>
        {heading}
        <p className="text-sm text-fg2">
          {value === undefined
            ? t("Insert a value or use the advanced options.")
            : value === null
              ? t("Empty value")
              : (source ?? t("Custom value. Open the advanced options to review it."))}
        </p>
      </>
    );
  } else {
    control = (
      <>
        {heading}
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
          {array && (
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
          )}
        </div>
      </>
    );
  }
  return (
    <div
      ref={container}
      data-workflow-input={path}
      tabIndex={-1}
      aria-label={field.label}
      aria-describedby={warnings.length ? issuesId : undefined}
      aria-invalid={errors.length > 0 || undefined}
      className="relative flex min-w-0 flex-col gap-1.5 rounded-sm wrap-anywhere focus-visible:outline-1 focus-visible:outline-focus"
    >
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
  const draft = pending && sameValue(pending.base, value) ? pending : undefined;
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
      {draft && (
        <p role="status" className="text-sm text-fg2">
          {t("The step still uses the previous value until you apply these edits.")}
        </p>
      )}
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
