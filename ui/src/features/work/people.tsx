import { useState } from "react";
import type { Task, TaskPerson } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Select } from "@/kit";
import { useMay } from "@/shell/role";
import { taskSnapshot } from "./review";

export function useResponsiblePeople() {
  const supported = useHas("tasks.people");
  const query = useOp("tasks.people", {}, { enabled: supported, topics: ["devices"], every: 60_000 });
  const people = query.data ?? [];
  const me = people.find((p) => p.mine);
  function name(key: string) {
    const member = people.find((p) => p.key === key);
    if (!member) return t("Previous assignee unavailable");
    if (member.mine) return t("You");
    if (member.owner) return t("Workspace owner");
    const value = member.name.trim();
    if (!value) return t("Teammate {id}", { id: key.slice(0, 6) });
    return people.some((p) => p.key !== member.key && p.name.trim() === value) ||
      value === t("You") ||
      value === t("Workspace owner")
      ? value + " · " + key.slice(0, 6)
      : value;
  }
  return { people, me, name, error: query.error };
}

export function PersonPicker({
  current,
  choose,
  disabled,
  includeOthers,
}: {
  current?: string;
  choose: (person?: TaskPerson) => void;
  disabled: boolean;
  includeOthers: boolean;
}) {
  const { people, me, name } = useResponsiblePeople();
  const available = people.filter((p) => p.mine || includeOthers || me?.owner);
  return (
    <Field label={t("Person responsible")}>
      <Select
        value={current ?? "none"}
        disabled={disabled}
        onChange={(v) => {
          if (v === "none") choose();
          else {
            const p = available.find((p) => p.key === v);
            if (p) choose(p);
          }
        }}
        options={[
          ...(current && !available.some((p) => p.key === current)
            ? [{ value: current, label: name(current) }]
            : []),
          ...available.map((p) => ({ value: p.key, label: name(p.key) })),
          { value: "none", label: t("Nobody yet") },
        ]}
      />
    </Field>
  );
}

export function Responsible({
  task,
  disabled,
  readOnly,
}: {
  task: Task;
  disabled: boolean;
  readOnly?: boolean;
}) {
  const { people, me, name, error } = useResponsiblePeople();
  const may = useMay("tasks.assign_person");
  const [decision, set] = useState<{ original: Task; person?: TaskPerson }>();
  const give = useAction("tasks.assign_person", { onSuccess: () => set(undefined) });
  const key = task.responsibility?.person_key ?? undefined;
  const mine = !!key && me?.key === key;
  if (!people.length && !key) return null;
  if (
    readOnly ||
    !may ||
    !me ||
    (!me.owner && key && !mine) ||
    task.state === "done" ||
    task.state === "cancelled"
  ) {
    return key ? (
      <p className="mb-4 text-sm text-fg2">
        {t("Person responsible")} · {name(key)}
      </p>
    ) : null;
  }
  const target = decision?.person;
  const changed =
    !!decision &&
    (JSON.stringify(taskSnapshot(decision.original)) !== JSON.stringify(taskSnapshot(task)) ||
      (target && !people.some((p) => p.key === target.key && p.name === target.name)));
  const busy = disabled || give.isPending;
  return (
    <div className="mb-5 space-y-2 rounded-lg border border-line p-3">
      <PersonPicker
        current={decision ? target?.key : key}
        disabled={busy}
        includeOthers={mine}
        choose={(person) => set(person?.key === key ? undefined : { original: task, person })}
      />
      <p className="text-xs text-fg2">
        {t("This person follows up. Changing them leaves the agent and workspace access as they are.")}
      </p>
      {decision && (
        <>
          {changed && (
            <p role="alert" className="text-sm">
              {t("The task or team changed. Close this review and choose again.")}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button
              kind="primary"
              disabled={busy || changed || !!error}
              busy={give.isPending}
              onClick={() =>
                give.mutate({
                  id: task.id,
                  expected: taskSnapshot(decision.original),
                  choice: target
                    ? { action: "assign", person: { key: target.key, name: target.name } }
                    : { action: "clear" },
                })
              }
            >
              {!target
                ? t("Remove assignment")
                : target.mine
                  ? t("Take responsibility")
                  : t("Assign to {person}", { person: name(target.key) })}
            </Button>
            <Button disabled={busy} onClick={() => set(undefined)}>
              {t("Cancel")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}
