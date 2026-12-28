import type { RequestedTool } from "@/contracts";
import type { DraftSkill } from "./use-here";

export type AgentMention = { id: string; label: string; name?: string };

/** Both choices bind to the same recipient. Never replace an explicit recipient with a saved choice. */
export function requestedSelections(
  agent: string | undefined,
  to: string[],
  skill?: DraftSkill,
  tool?: RequestedTool,
): { to: string[]; skills?: string[]; expect_skills?: string[]; requested_tool?: RequestedTool } | undefined {
  if (!skill && !tool) return { to };
  if (
    !agent ||
    (skill && skill.agent !== agent) ||
    (tool && tool.agent_id !== agent) ||
    to.some((id) => id !== agent)
  )
    return;
  return {
    to: [agent],
    ...(skill && { skills: [skill.id], expect_skills: [skill.revision] }),
    ...(tool && { requested_tool: tool }),
  };
}

/** Keep invalid saved references visible and blocked until removed. */
export function readMentions(value: unknown): AgentMention[] | undefined {
  if (value === undefined) return;
  const invalid = { id: "", label: "" };
  if (!Array.isArray(value)) return [invalid];
  const seen = new Set<string>();
  return value.map((item): AgentMention => {
    if (
      typeof item?.id !== "string" ||
      !item.id ||
      typeof item.label !== "string" ||
      !item.label ||
      (item.name !== undefined && typeof item.name !== "string") ||
      seen.has(item.id)
    )
      return invalid;
    seen.add(item.id);
    return { id: item.id, label: item.label, ...(item.name !== undefined && { name: item.name }) };
  });
}

export function completionAt(text: string, start: number, end: number) {
  if (start !== end || start > text.length) return;
  const found = /(?:^|\s)([@/])([^\s@/]{0,72})$/.exec(text.slice(0, start));
  if (!found) return;
  const mark = found[1]!;
  const typed = found[2]!;
  const at = start - typed.length - 1;
  if (inQuotedLine(text, at)) return;
  return { mark, typed: typed.toLowerCase(), start: at, end: start };
}

/** A command in quoted prose or inline code is an example. */
export function inQuotedLine(text: string, at: number) {
  const before = text.slice(text.lastIndexOf("\n", at - 1) + 1, at);
  if (/^[ \t]*>/.test(before)) return true;
  let open = 0;
  for (const [marks] of before.matchAll(/`+/g)) {
    if (marks.length === open) open = 0;
    else if (!open) open = marks.length;
  }
  return open > 0;
}
