import { Target, Pencil } from "lucide-react";
import { type FormEvent, useState } from "react";
import type { Money, MoneyGoal } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, IconButton, MoneyInput, Progress, Section, money } from "@/kit";
import { Fig } from "./briefing";
import { useMay } from "@/shell/role";

/** The month's goal, once there is one or there is money to measure. */
export function Goal({ goal: g }: { goal?: MoneyGoal }) {
  const [editing, setEditing] = useState(false);
  const may = useMay("money.goal_save");
  if (!g) return null;
  if (!g.goal_minor && !g.paid.minor && !g.owed.minor)
    return may ? (
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <div className="flex items-center gap-2 text-sm font-medium text-fg2">
          <Target size={16} aria-hidden />
          {t("Monthly goal")}
        </div>
        <Button size="sm" kind="ghost" onClick={() => setEditing(true)}>
          {t("Set a goal")}
        </Button>
        {editing && <GoalDialog now={null} currency={g.currency} onClose={() => setEditing(false)} />}
      </div>
    ) : null;
  const of = (minor: number) => money({ minor, currency: g.currency });
  return (
    <Section title={t("This month")} className="mb-0! w-full">
      <div className="nums flex flex-wrap items-baseline gap-x-2 gap-y-1 py-1 wrap-anywhere">
        <span className="min-w-0 text-2xl font-semibold tracking-tight">
          <Fig ids={g.paid.ids} list="/money?view=payment">
            {of(g.paid.minor)}
          </Fig>
        </span>
        <span className="text-sm text-fg2">{t("Received after refunds")}</span>
      </div>
      {g.owed.minor > 0 && (
        <p className="mt-1 text-sm text-fg2 wrap-anywhere">
          <Fig ids={g.owed.ids} list="/money">
            {t("{owed} still owed on invoices issued this month", { owed: of(g.owed.minor) })}
          </Fig>
        </p>
      )}
      <div className="mt-1 flex flex-wrap items-center gap-2 text-sm text-fg2 wrap-anywhere">
        {g.goal_minor ? t("Goal · {amount}", { amount: of(g.goal_minor) }) : null}
        {!may ? null : g.goal_minor ? (
          <IconButton size="sm" icon={Pencil} label={t("Change the goal")} onClick={() => setEditing(true)} />
        ) : (
          <Button size="sm" kind="ghost" className="-ml-2" onClick={() => setEditing(true)}>
            {t("Set a goal")}
          </Button>
        )}
      </div>
      {Boolean(g.goal_minor) && (
        <Progress
          value={g.paid.minor}
          soon={g.owed.minor}
          of={g.goal_minor ?? 0}
          label={t("Received towards the goal")}
          className="mt-1.5"
        />
      )}
      {editing && (
        <GoalDialog
          now={g.goal_minor ? { minor: g.goal_minor, currency: g.currency } : null}
          currency={g.currency}
          onClose={() => setEditing(false)}
        />
      )}
    </Section>
  );
}

function GoalDialog({
  now,
  currency,
  onClose,
}: {
  now: Money | null;
  currency: string;
  onClose: () => void;
}) {
  const [value, setValue] = useState<Money | null>(now);
  const save = useAction("money.goal_save", { onSuccess: onClose });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (value) save.mutate({ monthly_minor: value.minor, currency: value.currency });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Monthly goal")}
      width="sm"
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="goal" busy={save.isPending} disabled={!value?.minor}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id="goal" onSubmit={submit}>
        <Field label={t("To bring in each month")} error={save.error?.message}>
          <MoneyInput autoFocus currency={currency} value={value} onChange={setValue} />
        </Field>
      </form>
    </Dialog>
  );
}
