/** A reviewable, manual count against the exact log that was on screen when the form opened. */
import { useId, useState } from "react";
import type { PlanGoalNow, PlanWeek } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Segmented, Dialog, ErrorNote, Field, Input, Textarea, date } from "@/kit";
import { useProof, type useSources } from "./proof";

export function LogProgress({
  week,
  goal,
  owner,
  sources,
  close,
  refresh,
}: {
  week: PlanWeek;
  goal: PlanGoalNow;
  owner: boolean;
  sources: ReturnType<typeof useSources>;
  close: () => void;
  refresh: () => void;
}) {
  const form = useId();
  const [seen] = useState(() => ({ version: week.version, from: week.from, entries: goal.notes.length }));
  const [mode, change] = useState<"add" | "subtract">("add");
  const [amount, setAmount] = useState("1");
  const [note, setNote] = useState("");
  const save = useAction("plans.progress", {
    quiet: true,
    onSuccess: () => {
      refresh();
      close();
    },
  });
  const correcting = owner && mode === "subtract";
  const proof = useProof(goal, sources, correcting);
  const stale =
    seen.from !== week.from || seen.version !== week.version || seen.entries !== goal.notes.length;
  const quantity = Number(amount);
  const max = correcting ? Math.min(goal.done, 10000) : 10000;
  const valid = Number.isInteger(quantity) && quantity >= 1 && quantity <= max;
  const number = correcting ? -quantity : quantity;
  const disabled = stale || !valid || !proof.valid || save.isPending || save.isSuccess;
  return (
    <Dialog
      open
      title={t("Log progress")}
      onOpenChange={(v) => {
        if (!v && !save.isPending) close();
      }}
      actions={
        <>
          {stale ? (
            <p role="alert" className="w-full text-sm text-fail">
              {t("The week, plan or total changed. Close this form and review the latest entries.")}
            </p>
          ) : (
            save.error && <ErrorNote className="w-full" error={save.error} />
          )}
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" form={form} type="submit" disabled={disabled} busy={save.isPending}>
            {correcting ? t("Save correction") : t("Save progress")}
          </Button>
        </>
      }
    >
      <form
        id={form}
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (disabled) return;
          save.mutate(
            {
              id: week.plan_id,
              goal: goal.what,
              number,
              note: note.trim(),
              evidence: proof.evidence,
              expect: seen,
            },
            { onError: refresh },
          );
        }}
      >
        <div>
          <p className="text-sm text-mute">
            {date(Date.parse(week.from + "T12:00:00"))} – {date(Date.parse(week.to + "T12:00:00"))}
          </p>
          <h3 className="font-semibold wrap-anywhere">{goal.what}</h3>
        </div>
        <div className="flex flex-wrap items-end gap-3">
          {owner && goal.done > 0 && (
            <Segmented
              label={t("Change the count")}
              value={mode}
              onChange={change}
              options={[
                { value: "add", label: t("Add") },
                { value: "subtract", label: t("Subtract") },
              ]}
            />
          )}

          <Field
            className="w-24"
            label={t("Quantity")}
            error={!valid ? t("Enter 1 to {max}", { max }) : undefined}
          >
            <Input
              type="number"
              inputMode="numeric"
              min={1}
              max={max}
              step={1}
              required
              value={amount}
              onChange={(e) => setAmount(e.target.value)}
            />
          </Field>
          <p className="nums pb-2 text-fg2" aria-live="polite">
            {valid &&
              !stale &&
              t("New total · {done} of {target}", { done: goal.done + number, target: goal.target })}
          </p>
        </div>
        {proof.picker}
        <Field label={t("Note")} optional>
          <Textarea rows={2} value={note} maxLength={300} onChange={(e) => setNote(e.target.value)} />
        </Field>
        <p className="text-sm text-fg2">
          {t("Visible to everyone with this plan. Logging progress does not record a payment.")}
        </p>
      </form>
    </Dialog>
  );
}
