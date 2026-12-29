/** A workflow asks something. Answered here, on the run, and wherever else it is shown. */
import { useState } from "react";
import type { WorkflowField, WorkflowQuestion } from "@/contracts";
import { useAction, useFiles } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Field, Input, Select, Textarea, Time } from "@/kit";
import { when } from "@/kit";

export type Answers = Record<string, unknown>;
export const firstAnswers = (fields: WorkflowField[], given?: Answers): Answers =>
  Object.fromEntries(
    fields.flatMap((f) => {
      const v = given?.[f.id] ?? f.default;
      return v === undefined || v === null ? [] : [[f.id, v]];
    }),
  );
/** The first field that still has to be filled in. */
export const unfilled = (fields: WorkflowField[], v: Answers) =>
  fields.find((f) => {
    const x = v[f.id];
    return f.required && (x === undefined || x === null || x === "" || (Array.isArray(x) && !x.length));
  });

export function Form({
  fields,
  value,
  onChange,
}: {
  fields: WorkflowField[];
  value: Answers;
  onChange: (v: Answers) => void;
}) {
  return fields.map((f, i) => (
    <FormInput
      key={f.id}
      field={f}
      first={i === 0}
      value={value[f.id]}
      onChange={(v) => {
        const next = { ...value, [f.id]: v };
        if (v === undefined || v === "") delete next[f.id];
        onChange(next);
      }}
    />
  ));
}
function FormInput({
  field: f,
  value,
  onChange,
  first,
}: {
  field: WorkflowField;
  value: unknown;
  onChange: (v: unknown) => void;
  first: boolean;
}) {
  const label = f.label || f.id;
  const text = typeof value === "string" || typeof value === "number" ? String(value) : "";
  if (f.kind === "yes_no") return <Checkbox label={label} checked={value === true} onChange={onChange} />;
  if (f.kind === "file") return <FileInput field={f} value={text} onChange={onChange} />;
  return (
    <Field label={label} hint={f.help ?? undefined} optional={!f.required}>
      {f.kind === "choice" ? (
        <Select
          value={text}
          onChange={onChange}
          options={(f.options ?? []).map((o) => ({ value: o, label: o }))}
        />
      ) : f.kind === "choices" ? (
        <span className="flex flex-col gap-1.5">
          {(f.options ?? []).map((o) => {
            const picked = Array.isArray(value) ? (value as string[]) : [];
            return (
              <Checkbox
                key={o}
                label={o}
                checked={picked.includes(o)}
                onChange={(on) => onChange(on ? [...picked, o] : picked.filter((x) => x !== o))}
              />
            );
          })}
        </span>
      ) : f.kind === "long_text" || f.kind === "list" ? (
        <Textarea
          autoFocus={first}
          placeholder={f.kind === "list" ? t("One on each line") : undefined}
          value={Array.isArray(value) ? (value as string[]).join("\n") : text}
          onChange={(e) => onChange(f.kind === "list" ? e.target.value.split("\n") : e.target.value)}
          onBlur={(e) => {
            if (f.kind === "list")
              onChange(
                e.target.value
                  .split("\n")
                  .map((x) => x.trim())
                  .filter(Boolean),
              );
          }}
        />
      ) : f.kind === "number" || f.kind === "integer" ? (
        <NumberInput value={value} whole={f.kind === "integer"} onChange={onChange} first={first} />
      ) : (
        <Input
          autoFocus={first}
          type={f.kind === "date" ? "date" : f.kind === "date_time" ? "datetime-local" : "text"}
          value={text}
          onChange={(e) => onChange(e.target.value)}
        />
      )}
    </Field>
  );
}
function NumberInput({
  value,
  whole,
  onChange,
  first,
}: {
  value: unknown;
  whole: boolean;
  onChange: (v: unknown) => void;
  first: boolean;
}) {
  const [text, setText] = useState(value === undefined || value === null ? "" : String(value));
  return (
    <Input
      autoFocus={first}
      inputMode={whole ? "numeric" : "decimal"}
      value={text}
      onChange={(e) => {
        const typed = e.target.value.replace(whole ? /[^\d-]/g : /[^\d.,-]/g, "");
        setText(typed);
        const n = Number(typed.replaceAll(",", ""));
        onChange(typed && Number.isFinite(n) ? n : undefined);
      }}
    />
  );
}
function FileInput({
  field: f,
  value,
  onChange,
}: {
  field: WorkflowField;
  value: string;
  onChange: (v: unknown) => void;
}) {
  const files = useFiles();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  return (
    <Field label={f.label || f.id} hint={f.help ?? undefined} optional={!f.required}>
      <span className="flex items-center gap-2">
        <Button asChild busy={busy}>
          <label>
            {value ? t("Choose another file") : t("Choose a file")}
            <input
              type="file"
              className="sr-only"
              onChange={(e) => {
                const file = e.target.files?.[0];
                if (!file) return;
                setBusy(true);
                void files
                  .upload(file)
                  .then((x) => {
                    setName(x.name);
                    onChange(x.id);
                  })
                  .finally(() => setBusy(false));
              }}
            />
          </label>
        </Button>
        <span className="min-w-0 truncate text-sm text-mute">{busy ? t("Adding it") : name || value}</span>
      </span>
    </Field>
  );
}

/** The question itself, with its buttons. */
export function QuestionCard({
  question: q,
  onDone,
  titled,
}: {
  question: WorkflowQuestion;
  onDone?: () => void;
  titled?: boolean;
}) {
  const [values, setValues] = useState<Answers>(() => firstAnswers(q.fields));
  const [missing, setMissing] = useState<string | null>(null);
  const answer = useAction("workflows.answer", { onSuccess: onDone });
  const send = (choice?: string) => {
    if (answer.isPending) return;
    const gap = unfilled(q.fields, values);
    if (gap) return setMissing(t("Fill in “{field}” first.", { field: gap.label || gap.id }));
    setMissing(null);
    answer.mutate({ id: q.id, choice, values });
  };
  return (
    <section aria-label={q.question} className="rounded-md border border-wait-ring/60 bg-surface">
      <div className="flex flex-col gap-3 p-4">
        <div>
          <p className="text-sm text-wait-strong">
            {titled ? t("{workflow} asks", { workflow: q.title }) : t("It asks you")}
          </p>
          <p className="mt-0.5 font-medium text-pretty whitespace-pre-wrap">{q.question}</p>
          {q.details && <p className="mt-1 whitespace-pre-wrap text-fg2 wrap-anywhere">{q.details}</p>}
        </div>
        {q.fields.length > 0 && <Form fields={q.fields} value={values} onChange={setValues} />}
        {missing && (
          <p role="alert" className="text-sm text-fail">
            {missing}
          </p>
        )}
        <div className="flex flex-wrap items-center gap-2">
          {q.choices.length ? (
            q.choices.map((c, i) => (
              <Button
                key={c.id}
                kind={i === 0 ? "primary" : "plain"}
                disabled={answer.isPending}
                busy={answer.isPending && answer.variables?.choice === c.id}
                onClick={() => send(c.id)}
              >
                {c.label || c.id}
              </Button>
            ))
          ) : (
            <Button kind="primary" busy={answer.isPending} onClick={() => send()}>
              {t("Answer")}
            </Button>
          )}
          <span className="ml-auto text-sm text-mute">
            {q.until ? t("Waits until {time}", { time: when(q.until) }) : <Time at={q.asked_at} />}
          </span>
        </div>
      </div>
    </section>
  );
}
