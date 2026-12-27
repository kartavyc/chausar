import { createContext } from "react";
import type { Agent, Skill } from "@/contracts";
/** Only a writable direct chat can receive a skill from its own transcript.
 * A reused suggestion panel never targets a global active conversation. */
export const SkillTarget = createContext<{ agent: Agent; area: string; focus: () => void } | null>(null);
export type DraftSkill = { id: string; name: string; revision: string; agent: string };
export function selectedSkill(skill: Skill, agent: Agent): DraftSkill {
  return { id: skill.id, name: skill.name, revision: skill.current!.id, agent: agent.id };
}
