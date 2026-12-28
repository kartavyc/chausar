import type { Agent } from "@/contracts";
import { useOp } from "@/engine";
import { Face } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Checkbox, Load } from "@/kit";

export type TemplateSelection = { portrait_revision?: string; skill_ids?: string[]; routine_ids?: string[] };

export function useAgentTemplateParts(agent?: Agent) {
  const skills = useOp(
    "skills.list",
    {},
    {
      enabled: !!agent,
      select: (rows) =>
        rows.filter(({ id, state, origin, current }) => {
          const meta = current?.meta;
          return (
            agent?.skills?.includes(id) &&
            state === "active" &&
            origin === "owner" &&
            current?.state === "current" &&
            current.files.length === 0 &&
            meta !== null &&
            typeof meta === "object" &&
            !Array.isArray(meta) &&
            Object.keys(meta).length === 0
          );
        }),
    },
  );
  const routines = useOp(
    "routines.list",
    {},
    {
      enabled: !!agent,
      select: (rows) =>
        rows.filter(
          ({ state, origin, hands, check, ends_at, schedule, do: action }) =>
            state === "paused" &&
            origin === "owner" &&
            hands?.length === 0 &&
            check == null &&
            ends_at == null &&
            schedule.at == null &&
            (schedule.cron || schedule.crons?.length || schedule.every) &&
            "agent_id" in action &&
            action.agent_id === agent?.id &&
            action.conversation_id == null &&
            action.choice == null,
        ),
    },
  );
  return { agent, skills, routines };
}

export function AgentTemplateParts({
  options,
  selection,
  onChange,
}: {
  options: ReturnType<typeof useAgentTemplateParts>;
  selection: TemplateSelection;
  onChange: (next: TemplateSelection) => void;
}) {
  const { agent } = options;
  const revision = agent?.portrait;
  return (
    <>
      {agent && revision && (
        <div className="flex items-center gap-3">
          <Face agent={agent} size={48} />
          <Checkbox
            label={t("Include this agent’s picture")}
            checked={selection.portrait_revision === revision}
            onChange={(checked) =>
              onChange({ ...selection, portrait_revision: checked ? revision : undefined })
            }
          />
        </div>
      )}
      <Load query={options.skills} rows={1}>
        {(skills) => (
          <Parts
            legend={t("Skills to include")}
            hint={t("Recipients receive drafts to review and accept.")}
            choices={skills.map(({ id, name }) => ({ id, label: name }))}
            selected={selection.skill_ids ?? []}
            onChange={(skill_ids) => onChange({ ...selection, skill_ids })}
          />
        )}
      </Load>
      <Load query={options.routines} rows={1}>
        {(routines) => (
          <Parts
            legend={t("Routines to include")}
            hint={t("Recipients receive these routines paused.")}
            choices={routines.map(({ id, title }) => ({ id, label: title }))}
            selected={selection.routine_ids ?? []}
            onChange={(routine_ids) => onChange({ ...selection, routine_ids })}
          />
        )}
      </Load>
    </>
  );
}

function Parts({
  legend,
  hint,
  choices,
  selected,
  onChange,
}: {
  legend: string;
  hint: string;
  choices: { id: string; label: string }[];
  selected: string[];
  onChange: (ids: string[]) => void;
}) {
  if (!choices.length) return null;
  const chosen = choices.filter(({ id }) => selected.includes(id)).map(({ id }) => id);
  const limit = 32;
  return (
    <fieldset className="grid gap-2">
      <legend className="font-medium">{legend}</legend>
      <p className="text-sm text-fg2">{hint}</p>
      {choices.map(({ id, label }) => (
        <Checkbox
          key={id}
          label={label}
          checked={chosen.includes(id)}
          disabled={chosen.length >= limit && !chosen.includes(id)}
          onChange={(checked) => onChange(checked ? [...chosen, id] : chosen.filter((value) => value !== id))}
        />
      ))}
      {chosen.length >= limit && (
        <p className="text-sm text-fg2">{t("Choose up to {count}.", { count: limit })}</p>
      )}
    </fieldset>
  );
}
