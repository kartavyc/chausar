import { useQueryClient } from "@tanstack/react-query";
import type { Agent, Skill } from "@/contracts";
import { useAction, useOp, useOperations } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, List, Load, Row, Section, confirm, toast } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { newChatArea } from "@/features/chat/new-draft";
import { selectedSkill } from "@/features/chat/use-here";
import { Draft } from "../market/launch-draft";
import { SkillCopies } from "./skill-folders";
import { agentName } from "./names";
import { Face, useAgents } from "./use-agents";

// Keep these rules in step with skill::offered. An empty list follows the
// workspace defaults, including future ordinary skills. It never means none.
const NONE = "@none";
export const activeSkill = (s: Skill) => s.state === "active" && !!s.current;
export function hasSkill(a: Agent, s: Skill) {
  const origin = s.origin.trim();
  return (
    activeSkill(s) &&
    (a.skills?.length
      ? a.skills.includes(s.id)
      : !origin.startsWith("playbook:") && !origin.startsWith("skill-teaching:"))
  );
}

export function changeSkill(a: Agent, skill: Skill, skills: Skill[]): string[] {
  // Preserve explicit selections even for a temporarily inactive skill. For
  // default access, pin only what this agent actually has, never all ids.
  const from = a.skills?.length
    ? a.skills.filter((id) => id !== NONE)
    : skills.filter((s) => hasSkill(a, s)).map((s) => s.id);
  const next = hasSkill(a, skill) ? from.filter((id) => id !== skill.id) : [...from, skill.id];
  return next.length ? next : [NONE];
}

export function useSkillAccess() {
  const owner = useOwner();
  const can = useCan();
  const list = useOp("skills.list", {}, { topics: ["skill_versions"] });
  const cache = useQueryClient();
  const update = useAction("agents.update", {
    // This callback runs before the mutation leaves its pending state. An older
    // read in either view must never replace the confirmed selection.
    onSuccess: async (saved) => {
      const detail = { queryKey: ["agents.get", saved.workspace_id, { id: saved.id }] };
      const team = { queryKey: ["agents.list", saved.workspace_id] };
      await Promise.all([cache.cancelQueries(detail), cache.cancelQueries(team)]);
      const sync = (old: Agent) => (old.id === saved.id && old.updated_at <= saved.updated_at ? saved : old);
      cache.setQueriesData<Agent>(detail, (old) => old && sync(old));
      cache.setQueriesData<Agent[]>(team, (old) => old?.map(sync));
      // A cancelled read could also contain another owner's changes.
      await Promise.all([cache.invalidateQueries(detail), cache.invalidateQueries(team)]);
    },
  });
  const edit = !!owner && can("agents.update");
  const busy = update.isPending || !list.data || !!list.error;
  const save = (a: Agent, skills: string[]) => {
    if (!edit || busy || a.state === "archived") return;
    const input = { id: a.id, skills, expected_skills: a.skills ?? [] };
    update.mutate(input, {
      onSuccess: () => toast(t("Saved")),
      onError: () => {
        for (const op of ["agents.list", "agents.get", "skills.list"])
          void cache.invalidateQueries({ queryKey: [op, a.workspace_id] });
      },
    });
  };
  const toggle = (a: Agent, s: Skill) => {
    const skills = list.data;
    if (!skills || !skills.some((skill) => skill.id === s.id && activeSkill(skill))) return;
    save(a, changeSkill(a, s, skills));
  };
  const restore = async (a: Agent) => {
    if (
      await confirm({
        title: t("Use the default skills for {name}?", { name: agentName(a) }),
        about: t(
          "This replaces your selection with the workspace default. Skills from playbooks and teaching sessions require an explicit selection.",
        ),
        action: t("Use default skills"),
      })
    )
      save(a, []);
  };
  return { list, busy, edit, toggle, restore, none: (a: Agent) => save(a, [NONE]) };
}

export function skillMode(a: Agent) {
  if (!a.skills?.length)
    return t(
      "Uses the workspace default. Skills from playbooks and teaching sessions require an explicit selection.",
    );
  if (a.skills.includes(NONE)) return t("No skills are available to this agent.");
  return t("Only the skills marked here.");
}

/** Reachable from Installed → View skill and the agent’s own skill list. */
export function SkillAccess({ skill }: { skill: Skill }) {
  const { team, query } = useAgents();
  const can = useCan();
  const { list, edit, busy, toggle } = useSkillAccess();
  const operations = useOperations().data;
  const chat = can("messages.send") && can("conversations.create");
  return (
    <Section title={t("Who can use this skill?")}>
      <p className="mb-2 text-sm text-fg2">
        {edit
          ? t("Changing a default switches that agent to a fixed list. Its tools stay the same.")
          : t("Only the owner can change this.")}
      </p>
      {edit && operations && !operations.has("skills.folders") && (
        <p className="mb-2 text-sm text-fg2">
          {t(
            "Separate skill folders are unavailable on this computer. Agents can still ask Chausar for the saved steps.",
          )}
        </p>
      )}
      {list.error && <ErrorNote error={list.error} onRetry={() => void list.refetch()} />}
      <Load query={query}>
        {() => (
          <List>
            {team.map((a) => {
              const has = hasSkill(a, skill);
              return (
                <Row
                  key={a.id}
                  lead={<Face agent={a} size={28} />}
                  title={agentName(a)}
                  sub={has ? (a.skills?.length ? t("Has it") : t("Has it by default")) : t("Not given")}
                  stack
                  showActions
                  actions={
                    <>
                      {chat && has && a.state === "active" && (
                        <Draft
                          key={skill.current?.id}
                          area={a.lead ? "new" : newChatArea([a.id])}
                          skill={selectedSkill(skill, a)}
                        />
                      )}
                      {edit && has && <SkillCopies agent={a} skill={skill} />}
                      {edit && (
                        <Button
                          size="sm"
                          disabled={
                            busy ||
                            !!query.error ||
                            !list.data?.some((s) => s.id === skill.id && activeSkill(s))
                          }
                          onClick={() => toggle(a, skill)}
                        >
                          {has ? t("Take away") : t("Give")}
                        </Button>
                      )}
                    </>
                  }
                />
              );
            })}
          </List>
        )}
      </Load>
      {chat && team.some((a) => hasSkill(a, skill) && a.state === "active") && (
        <p className="mt-2 text-sm text-mute">
          {t("Chat opens a draft with this skill and revision selected. Nothing is sent.")}
        </p>
      )}
    </Section>
  );
}
