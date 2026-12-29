import { Target, Pencil } from "lucide-react";
import { type FormEvent, useState } from "react";
import type { Money } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, IconButton, MoneyInput, Progress, Section, money } from "@/kit";
import { useMay } from "@/shell/role";

/** The month's goal, once there is one or there is money to measure. */
export function Goal() {
  const enabled = useMay("money.goal");
  const goal = useOp("money.goal", {}, { enabled });
  const [editing, setEditing] = useState(false);
  const may = useMay("money.goal_save");
  const g = goal.isEnabled && !goal.error ? goal.data : undefined;
  if (!g) return null;
  if (!g.goal_minor && !g.paid.minor && !g.owed.minor)
    return may ? (
      <div className="mr-auto flex flex-wrap items-center gap-x-3 gap-y-1">
        <div className="flex items-center gap-2 text-sm font-medium text-fg2">
          <Target size={16} aria-hidden />
          {t("Monthly goal")}
        </div>
        <Button size="sm" onClick={() => setEditing(true)}>
          {t("Set a goal")}
        </Button>
        {editing && <GoalDialog now={null} currency={g.currency} onClose={() => setEditing(false)} />}
      </div>
    ) : null;
  const of = (minor: number) => money({ minor, currency: g.currency });
  return (
    <Section title={t("This month")} className="mb-0! w-full">
      <p className="nums flex flex-wrap items-baseline gap-x-2 py-1">
        <span className="text-xl font-semibold">{of(g.paid.minor)}</span>
        <span className="text-fg2">
          {g.goal_minor ? t("received of {goal}", { goal: of(g.goal_minor) }) : t("received")}
        </span>
        {g.owed.minor > 0 && (
          <span className="ml-auto text-sm text-mute">
            {t("{owed} still owed to you", { owed: of(g.owed.minor) })}
          </span>
        )}
        {!may ? null : g.goal_minor ? (
          <IconButton size="sm" icon={Pencil} label={t("Change the goal")} onClick={() => setEditing(true)} />
        ) : (
          <Button size="sm" onClick={() => setEditing(true)}>
            {t("Set a goal")}
          </Button>
        )}
      </p>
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
