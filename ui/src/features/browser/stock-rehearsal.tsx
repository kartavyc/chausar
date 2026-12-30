import { useState } from "react";
import type { Skill } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Load, Select } from "@/kit";
import { instructions, orderText, practice, rehearse, savedCheck, trials } from "./stock-lesson";
import { StockTable } from "./stock-table";

export function Rehearsal({ skill }: { skill: Skill }) {
  const ws = useWorkspace();
  const read = useAction("skills.get", { quiet: true });
  const [order, select] = useState(practice);
  const outcome = read.data && rehearse(skill, read.data, ws.id, order);
  const check = savedCheck(skill, ws.id);
  if (!check) return <p role="alert">{t("This draft cannot be rehearsed. Review it in Skills.")}</p>;
  return (
    <section className="grid gap-3 rounded-lg border border-line p-3 text-sm">
      <h3 className="font-semibold wrap-anywhere">{t("Draft skill · {name}", { name: skill.name })}</h3>
      <p>
        {t("Try the steps on a different sample order here. No agent runs, and the skill stays unaccepted.")}
      </p>
      <ol className="list-decimal pl-5">
        {instructions(check).map((step) => (
          <li key={step}>{step}</li>
        ))}
      </ol>
      <StockTable
        order={order}
        caption={
          <Select
            label={t("Sample order")}
            options={trials.map((trial) => ({ value: trial.item, label: orderText(trial) }))}
            value={order.item}
            disabled={read.isPending}
            onChange={(item) => {
              const next = trials.find((trial) => trial.item === item);
              if (next) {
                read.reset();
                select(next);
              }
            }}
          />
        }
      />
      <Button
        className="justify-self-start"
        busy={read.isPending}
        onClick={() => read.mutate({ id: skill.id })}
      >
        {t("Rehearse with this order")}
      </Button>
      {read.error && <p role="alert">{t("Could not check the draft. Reopen it and try again.")}</p>}
      {read.data && (
        <p role="status" className="font-medium">
          {outcome ?? t("The draft changed. Reopen it before trying again.")}
        </p>
      )}
    </section>
  );
}

export function SavedChecks({ close }: { close: () => void }) {
  const ws = useWorkspace();
  const skills = useOp("skills.list", {}, { topics: ["skills", "skill_versions"] });
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
      title={t("Rehearse a stock check")}
      about={t("Only unchanged draft lessons in this language and workspace are shown.")}
      actions={<Button onClick={close}>{t("Back")}</Button>}
    >
      {skills.error ? (
        <ErrorNote error={skills.error} onRetry={() => void skills.refetch()} />
      ) : (
        <Load query={skills}>
          {(all) => {
            const drafts = all.filter((s) => savedCheck(s, ws.id));
            return drafts.length ? (
              <div className="grid gap-3">
                {drafts.map((skill) => (
                  <Rehearsal key={skill.proposed!.id} skill={skill} />
                ))}
              </div>
            ) : (
              <p>{t("No matching draft lessons yet.")}</p>
            );
          }}
        </Load>
      )}
    </Dialog>
  );
}
