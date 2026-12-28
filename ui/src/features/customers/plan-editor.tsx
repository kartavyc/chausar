import { type RefObject, useId, useState } from "react";
import type { Object as Obj } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select } from "@/kit";
import { editablePlan, planDraft, planEdit, planTerms } from "./plan-terms";

type Props = {
  plan: Obj;
  customer: string;
  returnTo: RefObject<HTMLButtonElement | null>;
  close: () => void;
  saved: () => void;
  reload: (plan: Obj) => void;
};

const problemText = {
  title: "Give the plan a name first",
  day: "Enter a billing day from 1 to 31.",
  dates: "Enter a valid start date and an end date on or after it, if the plan ends.",
  prices: "Enter each price in the saved currency using digits and a decimal point if needed.",
  total: "The prices and quantities add up to an amount that is too large.",
};

export function PlanEditor(props: Props) {
  const terms = planTerms(props.plan, props.customer);
  return terms ? (
    <TermsForm {...props} terms={terms} />
  ) : (
    <Dialog
      open
      onOpenChange={(open) => !open && props.close()}
      title={t("Edit repeating bill")}
      returnTo={props.returnTo}
    >
      <ErrorNote error={{ message: t("The saved terms for this plan cannot be edited here.") }} />
    </Dialog>
  );
}

function TermsForm({
  plan,
  customer,
  returnTo,
  close,
  saved,
  reload,
  terms,
}: Props & {
  terms: NonNullable<ReturnType<typeof planTerms>>;
}) {
  const form = useId();
  const [draft, setDraft] = useState(() => planDraft(terms));
  const latest = useOp("objects.get", { id: plan.id }, { topics: ["money"] });
  const save = useAction("money.recurring_save", { quiet: true, onSuccess: saved });
  const edit = planEdit(terms, draft);
  const busy = save.isPending;
  const unavailable =
    latest.error?.code === "not_found" ||
    save.error?.code === "not_found" ||
    (latest.data && !editablePlan(latest.data, customer));
  const stale = save.error?.code === "conflict" || (latest.data && latest.data.version !== terms.version);
  const checked = !!latest.data && !latest.error && !unavailable && !stale;

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && close()}
      returnTo={returnTo}
      title={t("Edit repeating bill")}
      about={t("A draft invoice is raised each time. You issue it yourself.")}
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" type="submit" form={form} busy={busy} disabled={!checked || !edit.changed}>
            {t("Save changes")}
          </Button>
        </>
      }
    >
      <form
        id={form}
        noValidate
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          if (checked && !busy && edit.changed) save.mutate(edit.input);
        }}
      >
        <fieldset disabled={busy} className="flex flex-col gap-4">
          <Field label={t("Name of the plan")}>
            <Input value={draft.title} onChange={(e) => setDraft({ ...draft, title: e.target.value })} />
          </Field>
          <div className="grid grid-cols-2 gap-3">
            <Field label={t("How often")}>
              <Select
                value={draft.every}
                disabled={busy}
                onChange={(every) => setDraft({ ...draft, every })}
                options={[
                  { value: "month", label: t("Every month") },
                  { value: "quarter", label: t("Every three months") },
                  { value: "year", label: t("Every year") },
                ]}
              />
            </Field>
            <Field
              label={t("Day of the month")}
              hint={t("If that day is missing, use the last day of the month.")}
            >
              <Input
                inputMode="numeric"
                value={draft.day}
                onChange={(e) => setDraft({ ...draft, day: e.target.value })}
              />
            </Field>
            <Field label={t("Start date")}>
              <Input
                type="date"
                value={draft.starts}
                onChange={(e) => setDraft({ ...draft, starts: e.target.value })}
              />
            </Field>
            <Field label={t("End date")} optional>
              <Input
                type="date"
                value={draft.ends}
                onChange={(e) => setDraft({ ...draft, ends: e.target.value })}
              />
            </Field>
          </div>
          {terms.lines.map((line, index) => (
            <fieldset key={index} className="min-w-0 rounded-md border border-line px-3 pb-3">
              <legend className="max-w-full wrap-anywhere px-1">{line.description}</legend>
              <Field
                label={t("Price of one in {currency}", { currency: terms.currency })}
                hint={tn(line.qty, "1 unit", "{n} units", { n: line.qty })}
              >
                <Input
                  inputMode="decimal"
                  value={draft.prices[index]}
                  onChange={(e) => {
                    const prices = draft.prices.slice();
                    prices[index] = e.target.value;
                    setDraft({ ...draft, prices });
                  }}
                />
              </Field>
            </fieldset>
          ))}
        </fieldset>
        {edit.problem && (
          <p className="text-sm text-mute" aria-live="polite">
            {t(problemText[edit.problem])}
          </p>
        )}
        {unavailable ? (
          <ErrorNote
            error={{ message: t("This repeating bill is no longer available to edit for this customer.") }}
          />
        ) : latest.error ? (
          <ErrorNote error={latest.error} onRetry={() => void latest.refetch()} />
        ) : stale ? (
          <ErrorNote
            error={{
              message: t("This repeating bill changed while you were editing it."),
              recovery: t("Reload the saved terms to start again. Reloading replaces your unsaved changes."),
            }}
            action={
              <Button
                size="sm"
                busy={busy || latest.isFetching}
                onClick={async () => {
                  const result = await latest.refetch();
                  if (!result.error && result.data && editablePlan(result.data, customer))
                    reload(result.data);
                }}
              >
                {t("Reload saved terms")}
              </Button>
            }
          />
        ) : (
          save.error && <ErrorNote error={save.error} />
        )}
      </form>
    </Dialog>
  );
}
