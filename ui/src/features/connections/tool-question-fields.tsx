import { useId } from "react";
import { t } from "@/i18n";
import { Button, Checkbox, Field, Input, Select } from "@/kit";
import { type DraftValue, type QuestionField, choiceTitle, fieldTitle } from "./tool-question-values";

export function QuestionInput({
  field,
  value,
  disabled,
  onChange,
}: {
  field: QuestionField;
  value: DraftValue | undefined;
  disabled: boolean;
  onChange: (value: DraftValue | undefined) => void;
}) {
  const note = useId();
  const label = fieldTitle(field);
  const hint = (
    <>
      {field.help && <bdi>{field.help}</bdi>}
      {field.help && (field.min != null || field.max != null) && " · "}
      {limits(field)}
    </>
  );
  const clear = (
    <Button disabled={disabled} size="sm" onClick={() => onChange(undefined)}>
      {t("Clear")}
    </Button>
  );
  if (field.kind === "multi_choice") {
    const selected = Array.isArray(value) ? value : [];
    return (
      <fieldset className="flex flex-col gap-2" aria-describedby={note} disabled={disabled}>
        <legend className="mb-1 font-medium">
          <bdi>{label}</bdi>
          {!field.required && <span className="font-normal text-mute"> {t("(optional)")}</span>}
        </legend>
        <p id={note} className="text-sm text-mute">
          {hint}
        </p>
        {field.choices.map((choice) => (
          <Checkbox
            key={choice}
            label={choiceTitle(field, choice)}
            checked={selected.includes(choice)}
            disabled={disabled}
            onChange={(checked) =>
              onChange(checked ? [...selected, choice] : selected.filter((c) => c !== choice))
            }
          />
        ))}
        {!field.required && (
          <div className="self-start">
            {value !== undefined
              ? clear
              : (field.min ?? 0) === 0 && (
                  <Button disabled={disabled} size="sm" onClick={() => onChange([])}>
                    {t("Use empty selection")}
                  </Button>
                )}
          </div>
        )}
      </fieldset>
    );
  }
  const raw = typeof value === "string" ? value : "";
  const numeric = field.kind === "number" || field.kind === "integer";
  return (
    <Field
      label={label}
      optional={!field.required}
      hint={field.help || field.min != null || field.max != null ? hint : undefined}
    >
      {field.kind === "choice" || field.kind === "boolean" ? (
        <div className="flex gap-2">
          <Select
            value={raw || null}
            onChange={onChange}
            disabled={disabled}
            options={
              field.kind === "choice"
                ? field.choices.map((choice) => ({ label: choiceTitle(field, choice), value: choice }))
                : [
                    { value: "yes", label: t("Yes") },
                    { value: "no", label: t("No") },
                  ]
            }
          />
          {!field.required && raw && clear}
        </div>
      ) : (
        <Input
          type={numeric ? "number" : "text"}
          min={numeric ? (field.min ?? undefined) : undefined}
          max={numeric ? (field.max ?? undefined) : undefined}
          step={numeric ? (field.kind === "integer" ? 1 : "any") : undefined}
          disabled={disabled}
          value={raw}
          onChange={(e) => onChange(e.target.value)}
          autoComplete="off"
          spellCheck={false}
        />
      )}
    </Field>
  );
}

function limits(field: QuestionField) {
  const { min, max } = field;
  if (min == null || max == null) return min != null ? `≥ ${min}` : max != null ? `≤ ${max}` : "";
  if (field.kind === "multi_choice") return t("Choose {min} to {max}", { min, max });
  if (field.kind === "text") return t("{min} to {max} characters", { min, max });
  return `≥ ${min} · ≤ ${max}`;
}
