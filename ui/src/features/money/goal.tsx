import { useState } from "react";
import type { Money } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, MoneyInput, Waiting } from "@/kit";
import { useMay } from "@/shell/role";
import { GoalLine } from "../dashboards/goal";

export function Goal() {
  const may = useMay("money.goal_save");
  const enabled = useMay("money.goal");
  const goal = useOp("money.goal", {}, { enabled });
  const [editing, setEditing] = useState(false);
  if (!enabled) return null;
  if (goal.error) return <ErrorNote error={goal.error} onRetry={() => void goal.refetch()} />;
  if (!goal.data) return <Waiting rows={1} />;
  const g = goal.data;
  if (!may && !g.goal_minor) return null;
  return (
    <div className="mt-6 flex flex-wrap items-center justify-between gap-3 border-t border-line pt-4">
      {g.goal_minor && (
        <div className="min-w-0 grow basis-64">
          <h2 className="mb-2 font-medium">{t("Monthly goal")}</h2>
          <GoalLine g={g} />
        </div>
      )}
      {may && (
        <Button size="sm" kind="ghost" onClick={() => setEditing(true)}>
          {g.goal_minor ? t("Change goal") : t("Set a goal")}
        </Button>
      )}
      {editing && may && (
        <GoalDialog
          current={g.goal_minor ? { minor: g.goal_minor, currency: g.currency } : null}
          currency={g.currency}
          close={() => setEditing(false)}
        />
      )}
    </div>
  );
}

function GoalDialog({
  current,
  currency,
  close,
}: {
  current: Money | null;
  currency: string;
  close: () => void;
}) {
  const [value, setValue] = useState<Money | null>(current);
  const save = useAction("money.goal_save", { quiet: true, onSuccess: close });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Monthly goal")}
      width="sm"
      actions={
        <Button
          kind="primary"
          busy={save.isPending}
          why={!value && t("Type an amount first")}
          onClick={() => value && save.mutate({ monthly_minor: value.minor, currency: value.currency })}
        >
          {t("Save goal")}
        </Button>
      }
    >
      <Field label={t("Money to bring in each month")} error={save.error?.message}>
        <MoneyInput value={value} onChange={setValue} currency={currency} autoFocus />
      </Field>
    </Dialog>
  );
}
