import { SpokenText } from "@/features/chat/spoken-text";
import { type FormEvent, useState } from "react";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Select, Textarea } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useAgents } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { AgentFinder } from "./agent-finder";
import { PersonPicker, useResponsiblePeople } from "./people";
import type { Conversation, TaskPerson, Task, TaskCreate } from "@/contracts";

/** The end of a day typed as `2026-12-20`, in this device's time. */
const endOf = (day: string) => new Date(`${day}T23:59:59`).getTime();

export function NewTask({ onClose, conversation }: { onClose: () => void; conversation?: Conversation }) {
  const { team, lead } = useAgents();
  const [title, setTitle] = useState("");
  const [brief, setBrief] = useState("");
  const [outcome, setOutcome] = useState("");
  const [checks, setChecks] = useState("");
  const [selection, choose] = useState<{ id: string; update?: number }>();
  const [due, setDue] = useState("");
  const [person, setPerson] = useState<TaskPerson>();
  const { me, people, error } = useResponsiblePeople();
  const supportsPeople = useHas("tasks.create_for_person");
  const onSuccess = (x: Task) => {
    onClose();
    openPanel("task", x.id);
  };
  const create = useAction("tasks.create", { onSuccess });
  const assign = useAction("tasks.create_for_person", { onSuccess });
  const busy = create.isPending || assign.isPending;
  const available = team.filter(
    (a) => a.state === "active" && (!conversation || conversation.agent_ids.includes(a.id)),
  );
  const [first] = useState(() => conversation?.agent_ids[0] ?? lead?.id);
  const agent = selection?.id ?? first ?? "nobody";
  const setWho = (id: string) => choose({ id, update: available.find((a) => a.id === id)?.updated_at });
  const chosen = available.find((a) => a.id === agent);
  const criteria = checks
    .split("\n")
    .map((text) => text.trim())
    .filter(Boolean);
  const stale =
    (!!person &&
      (!!error ||
        !people.some((p) => p.key === person.key && p.name === person.name && (me?.owner || p.mine)))) ||
    (agent !== "nobody" && (!chosen || (selection && selection.update !== chosen.updated_at)));
  const valid = Boolean(title.trim()) && !stale;
  const draft = {
    conversation_id: conversation?.id,
    title,
    brief,
    outcome: [outcome, ...criteria].join("\n"),
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!valid || busy) return;
    const task: TaskCreate = {
      about: conversation ? { type: "conversation", id: conversation.id } : undefined,
      title: title.trim(),
      brief: brief.trim() || undefined,
      outcome: outcome.trim() || undefined,
      agent_id: chosen?.id,
      expected_agent_update: chosen?.updated_at,
      criteria,
      due_at: due ? endOf(due) : undefined,
    };
    if (person) assign.mutate({ task, person: { key: person.key, name: person.name } });
    else create.mutate(task);
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("New task")}
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="primary" type="submit" form="task" busy={busy} disabled={!valid}>
            {agent === "nobody" ? t("Add") : t("Add and start")}
            {chosen && <span className="max-w-24 truncate">· {agentName(chosen)}</span>}
          </Button>
        </>
      }
    >
      <form id="task" onSubmit={submit} className="flex flex-col gap-4">
        {conversation && (
          <p className="text-sm text-fg2">
            {t("The agent gets this brief. Include anything it needs from the chat.")}
          </p>
        )}
        <Field label={t("What needs doing")} error={assign.error?.message ?? create.error?.message}>
          <SpokenText single maxLength={140} autoFocus value={title} write={setTitle} />
        </Field>
        <Field label={t("What they should know")} optional>
          <SpokenText rows={3} value={brief} write={setBrief} />
        </Field>
        <Field label={t("It is done when")} optional>
          <SpokenText single value={outcome} write={setOutcome} />
        </Field>
        <Field label={t("Checklist")} optional>
          <Textarea
            rows={2}
            placeholder={t("One check per line")}
            value={checks}
            onChange={(e) => setChecks(e.target.value)}
          />
        </Field>
        {supportsPeople && me && (
          <>
            <PersonPicker
              current={person?.key}
              choose={(p) => {
                setPerson(p);
                if (p && !selection) choose({ id: "nobody" });
              }}
              disabled={busy}
              includeOthers={false}
            />
            {person && (
              <p className="text-sm text-fg2">
                {t("The person follows up. Choose an agent below only if you want one to start work.")}
              </p>
            )}
          </>
        )}
        <div className="flex gap-3 narrow:flex-col">
          <Field label={person ? t("AI agent") : t("Who")} className="flex-1">
            <Select
              value={agent}
              onChange={setWho}
              options={[
                ...available.map((a) => ({ value: a.id, label: agentName(a) })),
                { value: "nobody", label: t("Nobody yet") },
              ]}
            />
          </Field>
          <Field label={t("Due")} optional className="flex-1">
            <Input type="date" value={due} onChange={(e) => setDue(e.target.value)} />
          </Field>
        </div>
        {stale && (
          <p role="alert" className="text-sm text-wait-strong">
            {t("The team changed. Choose again before starting.")}
          </p>
        )}
        <AgentFinder
          current={chosen?.id}
          team={available}
          draft={draft}
          disabled={busy}
          select={(a) => setWho(a.id)}
        />
      </form>
    </Dialog>
  );
}
