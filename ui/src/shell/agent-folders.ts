import type { Agent, Conversation } from "@/contracts";
import { cleanText } from "@/features/agents/names";

export type AgentFolderGroup = {
  folder: string;
  agents: Agent[];
  unread: number;
  working: boolean;
  waiting: boolean;
};

/** Safe one-line folder label with direction overrides and control characters removed. */
export function folderName(folder: string | null | undefined): string {
  return cleanText(folder);
}

/**
 * Group visible agents in the active workspace into ungrouped entries (such as the built-in lead)
 * followed by alphabetically ordered named folders, preserving engine order within each group.
 */
export function groupAgentsByFolder(
  agents: Agent[],
  workspaceId: string,
): { ungrouped: Agent[]; folders: AgentFolderGroup[] } {
  const ungrouped: Agent[] = [];
  const byFolder = new Map<string, Agent[]>();
  for (const agent of agents) {
    if (agent.workspace_id !== workspaceId || agent.state === "archived" || agent.hidden) continue;
    const folder = folderName(agent.folder);
    if (!folder) {
      ungrouped.push(agent);
      continue;
    }
    const list = byFolder.get(folder);
    if (list) list.push(agent);
    else byFolder.set(folder, [agent]);
  }
  const folders = [...byFolder.entries()]
    .toSorted(([a], [b]) => a.localeCompare(b))
    .map(([folder, list]) => ({
      folder,
      agents: list,
      unread: list.reduce((sum, a) => sum + (a.unread > 0 ? a.unread : 0), 0),
      working: list.some((a) => a.state === "active" && a.activity === "working"),
      waiting: list.some((a) => a.state === "active" && a.activity === "waiting"),
    }));
  return { ungrouped, folders };
}

/**
 * Pick the most recently active non-archived, non-work conversation involving an agent
 * in the current workspace. Ignores pin ordering so a newer unpinned chat wins.
 */
export function pickLatestConversation(
  conversations: Conversation[],
  workspaceId: string,
  agentId: string,
): Conversation | undefined {
  let latest: Conversation | undefined;
  for (const c of conversations) {
    if (
      c.workspace_id !== workspaceId ||
      c.state === "archived" ||
      c.kind === "work" ||
      !c.agent_ids.includes(agentId)
    )
      continue;
    if (!latest || c.last_at > latest.last_at || (c.last_at === latest.last_at && c.id > latest.id)) {
      latest = c;
    }
  }
  return latest;
}

/**
 * Keep long lists compact while ensuring pinned, active, unread or currently working agents
 * stay immediately visible without expanding.
 */
export function compactAgents(
  agents: Agent[],
  limit: number,
  activeId?: string,
): { shown: Agent[]; hiddenCount: number } {
  if (agents.length <= limit) return { shown: agents, hiddenCount: 0 };
  const kept = new Set<string>();
  for (const agent of agents) {
    if (
      kept.size < limit ||
      agent.id === activeId ||
      agent.pinned ||
      agent.unread > 0 ||
      agent.activity === "working" ||
      agent.activity === "waiting"
    ) {
      kept.add(agent.id);
    }
  }
  const shown = agents.filter((a) => kept.has(a.id));
  return { shown, hiddenCount: agents.length - shown.length };
}
