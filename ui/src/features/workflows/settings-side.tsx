import { useState } from "react";
import type { WhenBusy, WorkflowSettings, WorkflowView } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Field, Input, Select, Textarea } from "@/kit";
import type { Def } from "./model";
import type { Names } from "./names";
import { Num } from "./setup";
import { Side } from "./side";

/** What holds for the workflow as a whole. */
export function SettingsSide({
  view: w,
  def,
  change,
  onClose,
}: {
  view: WorkflowView;
  def: Def;
  change: (f: (d: Def) => Def, merge?: string) => void;
  names: Names;
  onClose: () => void;
}) {
  const save = useAction("workflows.save");
  const [title, setTitle] = useState(w.title);
  const [about, setAbout] = useState(w.description);
  const s: WorkflowSettings = def.settings ?? {};
  const set = (x: Partial<WorkflowSettings>) =>
    change((d) => {
      const settings = { ...d.settings, ...x };
      for (const [k, v] of Object.entries(x))
        if (v === undefined) delete settings[k as keyof WorkflowSettings];
      return { ...d, settings };
    });
  return (
    <Side title={t("Settings")} onClose={onClose}>
      <div className="flex flex-col gap-5">
        <Field label={t("Name")}>
          <Input
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            onBlur={() => title.trim() && title !== w.title && save.mutate({ id: w.id, title: title.trim() })}
            onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
          />
        </Field>
        <Field label={t("What it is for")} optional>
          <Textarea
            value={about}
            onChange={(e) => setAbout(e.target.value)}
            onBlur={() => about !== w.description && save.mutate({ id: w.id, description: about.trim() })}
          />
        </Field>
        <Field
          label={t("Runs at the same time")}
          optional
          hint={t("Counting the ones that wait. Leave it empty for no limit.")}
        >
          <Num
            value={s.max_running ?? undefined}
            most={100}
            onChange={(max_running) => set({ max_running })}
          />
        </Field>
        {s.max_running ? (
          <Field label={t("If it is set off while that many are going")}>
            <Select<WhenBusy>
              value={s.when_busy ?? "queue"}
              onChange={(v) => set({ when_busy: v === "queue" ? undefined : v })}
              options={[
                { value: "queue", label: t("Wait in line") },
                { value: "skip", label: t("Leave this one out") },
              ]}
            />
          </Field>
        ) : null}
        <Field label={t("Stop a run after")} optional hint={t("In minutes, waiting included.")}>
          <Num
            value={s.timeout_minutes ?? undefined}
            most={525600}
            onChange={(timeout_minutes) => set({ timeout_minutes })}
          />
        </Field>
      </div>
    </Side>
  );
}
