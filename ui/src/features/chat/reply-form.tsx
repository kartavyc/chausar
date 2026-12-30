import { MessageSquareReply, Quote, RefreshCw, RotateCcw } from "lucide-react";
import { type FormEvent, type KeyboardEvent, use, useId, useMemo, useRef, useState } from "react";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Choices, Field, Input, Segmented, Select, Textarea, cx } from "@/kit";
import { useFormAnswer } from "./form-answer";
import { AddQuote } from "./quote-context";
import {
  MAX_QUOTE_CHARS,
  type ReplyFieldValue,
  type ReplyFormField,
  type ReplyFormSpec,
  type ReplyFormValues,
  changedFormCount,
  formHasSecretValues,
  formatReplyFormQuote,
  initialFormValues,
  validateReplyForm,
} from "./reply-blocks";

const CLEAR_SELECT = "\0none";
const INPUT_TYPES: Partial<Record<ReplyFormField["kind"], string>> = {
  date: "date",
  email: "email",
  phone: "tel",
};
const WIDE_KINDS = new Set<ReplyFormField["kind"]>([
  "long_text",
  "segmented",
  "choice",
  "multi_select",
  "checkbox",
]);

export default function ReplyForm({
  spec,
  source,
  messageId,
}: {
  spec: ReplyFormSpec;
  source: string;
  messageId?: string;
}) {
  const add = use(AddQuote);
  const readOnly = !add;
  const formRef = useRef<HTMLFormElement>(null);
  const [active, setActive] = useState({ source, spec });
  const [values, setValues] = useState<ReplyFormValues>(() => initialFormValues(spec));
  const [touched, setTouched] = useState<ReadonlySet<string>>(() => new Set());
  const [submitted, setSubmitted] = useState(false);
  const [drafted, setDrafted] = useState<{ snapshot: string; mode: "quote" | "reply" } | null>(null);

  const changes = useMemo(() => changedFormCount(active.spec, values), [active.spec, values]);
  const dirty = changes > 0 || drafted !== null;

  // Adopt an updated block automatically when untouched; protect local edits when dirty.
  if (source !== active.source && !dirty) {
    setActive({ source, spec });
    setValues(initialFormValues(spec));
    setTouched(new Set());
    setSubmitted(false);
    setDrafted(null);
  }
  const stale = source !== active.source;

  const current = active.spec;
  const errors = useMemo(() => validateReplyForm(current, values), [current, values]);
  const errorEntries = Object.entries(errors);
  const hasSecrets = useMemo(() => formHasSecretValues(current, values), [current, values]);
  const quoteText = useMemo(() => formatReplyFormQuote(current, values), [current, values]);
  const tooLong = quoteText.length > MAX_QUOTE_CHARS;
  const editedAfterQuote = drafted !== null && drafted.snapshot !== quoteText;
  const { answer, replied } = useFormAnswer(
    messageId,
    hasSecrets || errorEntries.length || tooLong || stale ? undefined : quoteText,
    editedAfterQuote ? undefined : drafted?.mode,
  );

  const update = (id: string, next: ReplyFieldValue) => {
    if (stale || readOnly) return;
    setValues((prev) => ({ ...prev, [id]: next }));
    setTouched((prev) => (prev.has(id) ? prev : new Set([...prev, id])));
  };

  const touch = (id: string) => {
    if (stale || readOnly) return;
    setTouched((prev) => (prev.has(id) ? prev : new Set([...prev, id])));
  };

  const reset = () => {
    if (stale || readOnly) return;
    setValues(initialFormValues(current));
    setTouched(new Set());
    setSubmitted(false);
    setDrafted(null);
  };

  const loadUpdated = () => {
    setActive({ source, spec });
    setValues(initialFormValues(spec));
    setTouched(new Set());
    setSubmitted(false);
    setDrafted(null);
  };

  const submit = (mode: "quote" | "reply" = "quote") => {
    if (stale || !add || answer) return;
    if (mode === "reply" && !messageId) return;
    if (errorEntries.length > 0) {
      setSubmitted(true);
      requestAnimationFrame(() => {
        formRef.current
          ?.querySelector<HTMLElement>(
            '[aria-invalid="true"], [data-invalid="true"] button, [data-invalid="true"] input, [data-invalid="true"] textarea',
          )
          ?.focus();
      });
      return;
    }
    if (hasSecrets || tooLong) {
      setSubmitted(true);
      return;
    }
    const added = add(quoteText, mode === "reply" ? { replyTo: messageId } : undefined);
    if (added === false) return;
    setSubmitted(false);
    setDrafted({ snapshot: quoteText, mode });
  };

  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    submit("quote");
  };

  const onKeyDown = (e: KeyboardEvent<HTMLFormElement>) => {
    if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && !e.nativeEvent.isComposing) {
      e.preventDefault();
      submit("quote");
    }
  };

  const status =
    answer === "sent"
      ? t("You sent these answers in this chat.")
      : answer === "saved"
        ? t("These answers are in a saved draft. Check it before replying again.")
        : answer === "reply"
          ? t("Reply prepared in your draft. Review and send when ready.")
          : answer === "quote"
            ? t("Added to your draft. Review and send when ready.")
            : replied
              ? t("You replied to this message. Check your earlier reply before adding more answers.")
              : editedAfterQuote
                ? t("Edited since adding to draft.")
                : t("Changes stay here until you add them to your draft.");
  const quoteReason = stale
    ? t("Load the updated block before quoting.")
    : hasSecrets
      ? t("Remove secret values before adding to your draft.")
      : tooLong
        ? t("Select up to 4,000 characters")
        : answer
          ? status
          : undefined;

  return (
    <form ref={formRef} noValidate onSubmit={onSubmit} onKeyDown={onKeyDown} className="@container space-y-3">
      {stale && (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line-strong bg-inner px-3 py-2 text-sm"
        >
          <p className="min-w-0 flex-1 text-fg">
            {t("This block changed. Review the updated version before quoting.")}
          </p>
          <Button size="sm" icon={RefreshCw} onClick={loadUpdated}>
            {t("Load updated block")}
          </Button>
        </div>
      )}
      <div className="flex flex-wrap items-center justify-between gap-2 text-sm text-fg2">
        <p className="min-w-0 flex-1 wrap-anywhere" dir="auto">
          {current.description ?? t("Review or adjust these fields, then add your answers to your draft.")}
        </p>
        <div className="flex items-center gap-2">
          {changes > 0 && (
            <span className="nums text-xs text-accent-text">{tn(changes, "1 change", "{n} changes")}</span>
          )}
          <Button
            kind="ghost"
            size="sm"
            icon={RotateCcw}
            disabled={changes === 0 || stale || readOnly}
            onClick={reset}
          >
            {t("Reset answers")}
          </Button>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-3 @[26rem]:grid-cols-2">
        {current.fields.map((field, index) => {
          const showError = submitted || touched.has(field.id);
          const prev = current.fields[index - 1];
          const next = current.fields[index + 1];
          const isolatedCompact =
            (!prev || WIDE_KINDS.has(prev.kind)) && (!next || WIDE_KINDS.has(next.kind));
          const spanFull = WIDE_KINDS.has(field.kind) || isolatedCompact;
          return (
            <div key={field.id} className={cx("min-w-0", spanFull && "col-span-full")}>
              <FormFieldControl
                field={field}
                value={values[field.id]}
                error={showError ? errors[field.id] : undefined}
                disabled={readOnly}
                stale={stale}
                onChange={(next) => update(field.id, next)}
                onBlur={() => touch(field.id)}
              />
            </div>
          );
        })}
      </div>

      {submitted && errorEntries.length > 0 && (
        <p role="alert" className="text-sm text-fail">
          {tn(
            errorEntries.length,
            "Check 1 field above before adding to your draft.",
            "Check {n} fields above before adding to your draft.",
          )}
        </p>
      )}

      <details className="text-sm">
        <summary className="w-fit cursor-pointer text-fg2 hover:text-fg">{t("Preview reply")}</summary>
        {hasSecrets ? (
          <p role="alert" className="mt-2 text-sm text-fail">
            {t("Remove secret values before adding to your draft.")}
          </p>
        ) : (
          <pre
            dir="auto"
            className="mt-2 max-h-48 overflow-auto rounded-md border border-line bg-inner p-2.5 font-sans text-sm whitespace-pre-wrap wrap-anywhere text-fg"
          >
            {quoteText}
          </pre>
        )}
      </details>

      <div className="flex flex-wrap items-center gap-2 border-t border-line pt-3">
        <p role="status" className="min-w-[10rem] flex-1 text-sm text-fg2">
          {readOnly ? t("This form is read-only until you can write in this chat.") : status}
        </p>
        {add && (
          <div className="flex flex-wrap items-center justify-end gap-2">
            {messageId && (
              <Button size="sm" icon={MessageSquareReply} why={quoteReason} onClick={() => submit("reply")}>
                {t("Reply to this in draft")}
              </Button>
            )}
            <Button kind="primary" size="sm" type="submit" icon={Quote} why={quoteReason}>
              {t("Quote answers in draft")}
            </Button>
          </div>
        )}
      </div>
    </form>
  );
}

function FormFieldControl({
  field,
  value,
  error,
  disabled,
  stale,
  onChange,
  onBlur,
}: {
  field: ReplyFormField;
  value: ReplyFieldValue | undefined;
  error?: string;
  disabled?: boolean;
  stale?: boolean;
  onChange: (next: ReplyFieldValue) => void;
  onBlur: () => void;
}) {
  const noteId = useId();
  const hasNote = Boolean(error || field.hint);
  const locked = Boolean(disabled || stale);

  if (field.kind === "checkbox") {
    return (
      <div className="flex flex-col gap-1" data-invalid={error ? "true" : undefined}>
        <Checkbox
          label={field.label}
          checked={value === true}
          disabled={locked}
          onChange={(on) => onChange(on)}
        />
        {hasNote && (
          <p
            id={noteId}
            role={error ? "alert" : undefined}
            className={cx("text-sm", error ? "text-fail" : "text-mute")}
          >
            {error ?? field.hint}
          </p>
        )}
      </div>
    );
  }

  if (field.kind === "multi_select") {
    const picked = Array.isArray(value) ? value : [];
    return (
      <fieldset
        className="flex min-w-0 flex-col gap-1.5"
        aria-describedby={hasNote ? noteId : undefined}
        data-invalid={error ? "true" : undefined}
      >
        <legend className="mb-1 font-medium">
          {field.label}
          {!field.required && <span className="font-normal text-mute"> {t("(optional)")}</span>}
        </legend>
        <div className="flex flex-col gap-1.5">
          {field.options.map((option) => (
            <Checkbox
              key={option.value}
              label={option.label}
              checked={picked.includes(option.value)}
              disabled={locked}
              onChange={(checked) =>
                onChange(checked ? [...picked, option.value] : picked.filter((item) => item !== option.value))
              }
            />
          ))}
        </div>
        {hasNote && (
          <p
            id={noteId}
            role={error ? "alert" : undefined}
            className={cx("text-sm", error ? "text-fail" : "text-mute")}
          >
            {error ?? field.hint}
          </p>
        )}
      </fieldset>
    );
  }

  if (field.kind === "segmented" || field.kind === "choice") {
    const text = typeof value === "string" ? value : "";
    return (
      <fieldset
        className="flex min-w-0 flex-col gap-1.5"
        aria-describedby={hasNote ? noteId : undefined}
        data-invalid={error ? "true" : undefined}
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <legend className="font-medium">
            {field.label}
            {!field.required && <span className="font-normal text-mute"> {t("(optional)")}</span>}
          </legend>
          {!field.required && text && (
            <Button kind="ghost" size="sm" disabled={locked} onClick={() => onChange("")}>
              {t("Clear")}
            </Button>
          )}
        </div>
        {field.kind === "segmented" ? (
          <Segmented
            label={field.label}
            value={text}
            onChange={(next) => onChange(next)}
            options={field.options.map((o) => ({ value: o.value, label: o.label, disabled: locked }))}
          />
        ) : (
          <Choices
            label={field.label}
            value={text}
            onChange={(next) => onChange(next)}
            options={field.options.map((o) => ({
              value: o.value,
              label: o.label,
              hint: o.hint,
              disabled: locked,
            }))}
          />
        )}
        {hasNote && (
          <p
            id={noteId}
            role={error ? "alert" : undefined}
            className={cx("text-sm", error ? "text-fail" : "text-mute")}
          >
            {error ?? field.hint}
          </p>
        )}
      </fieldset>
    );
  }

  const text = typeof value === "string" ? value : "";
  const label = field.kind === "number" && field.unit ? `${field.label} (${field.unit})` : field.label;

  return (
    <Field label={label} optional={!field.required} hint={field.hint} error={error}>
      {field.kind === "select" ? (
        <Select
          value={text || (field.required ? "" : CLEAR_SELECT)}
          disabled={locked}
          onChange={(next) => onChange(next === CLEAR_SELECT ? "" : next)}
          options={[
            ...(!field.required ? [{ value: CLEAR_SELECT, label: t("Not set") }] : []),
            ...field.options.map((o) => ({ value: o.value, label: o.label })),
          ]}
        />
      ) : field.kind === "long_text" ? (
        <Textarea
          value={text}
          placeholder={field.placeholder}
          maxLength={1500}
          disabled={disabled}
          readOnly={stale}
          onBlur={onBlur}
          onChange={(e) => onChange(e.target.value)}
        />
      ) : (
        <Input
          type={INPUT_TYPES[field.kind]}
          inputMode={field.kind === "number" ? "decimal" : undefined}
          className={field.kind === "number" ? "nums" : undefined}
          value={text}
          placeholder={field.placeholder}
          maxLength={field.kind === "number" ? 20 : field.kind === "phone" ? 24 : 400}
          disabled={disabled}
          readOnly={stale}
          onBlur={onBlur}
          onChange={(e) => onChange(e.target.value)}
        />
      )}
    </Field>
  );
}
