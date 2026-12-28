import type { Agent, Conversation, Me } from "@/contracts";
import type { Engine } from "@/engine";
import { agentName } from "@/features/agents/names";
import { chatAlertState } from "@/features/chat/chat-alert-state";
import { agentAccess, may } from "./role";

const id = /^[a-zA-Z0-9_-]{1,128}$/;
export const recentAgentOps = [
  "people.me",
  "workspaces.list",
  "agents.list",
  "conversations.list",
  "conversations.get",
  "messages.list",
  "messages.send",
] as const;
export type RecentAgent = { agent: string; chat: string; name: string };

export function readerKey(me: Me) {
  return JSON.stringify([me.role, me.device_id ?? null, me.host_owner === true]);
}

export function canAskFromTray(me: Me, workspace: string) {
  return (
    (me.role === "owner" || me.role === "member") &&
    (!me.workspaces || me.workspaces.includes(workspace)) &&
    recentAgentOps.every((op) => may(me, op))
  );
}

export function recentChat(chat: Conversation, workspace: string, now = Date.now()) {
  const origin = chat.origin?.trim();
  return (
    chat.workspace_id === workspace &&
    id.test(chat.id) &&
    chat.id !== "new" &&
    chat.id !== "people" &&
    chat.kind === "direct" &&
    chat.state === "open" &&
    !chat.channel_id &&
    chat.channel_state !== "archived" &&
    !chat.channel_quiet &&
    !chat.parent_id &&
    !chat.routine_run_id &&
    !origin?.startsWith("model-client:") &&
    !origin?.startsWith("skill-teaching:") &&
    chat.agent_ids.length === 1 &&
    id.test(chat.agent_ids[0]!) &&
    (chat.agent_access == null || chat.agent_access === "chat" || chat.agent_access === "manage") &&
    chatAlertState(chat.alerts_paused_until, now) === "usual"
  );
}

function eligible(agent: Agent, me: Me, workspace: string) {
  return (
    agent.workspace_id === workspace &&
    !agent.hidden &&
    agent.state === "active" &&
    (agent.reader_notify ?? agent.notify) !== "nothing" &&
    agentAccess(me, [agent.id], "chat")
  );
}

export function recentAgents(
  me: Me,
  workspace: string,
  agents: readonly Agent[],
  chats: readonly Conversation[],
  now = Date.now(),
): RecentAgent[] {
  if (!canAskFromTray(me, workspace)) return [];
  const byId = new Map(agents.filter((agent) => eligible(agent, me, workspace)).map((a) => [a.id, a]));
  const result: RecentAgent[] = [];
  for (const chat of chats.toSorted((a, b) => b.last_at - a.last_at)) {
    if (!recentChat(chat, workspace, now)) continue;
    const agent = byId.get(chat.agent_ids[0]!);
    if (!agent) continue;
    result.push({ agent: agent.id, chat: chat.id, name: agentName(agent) });
    if (result.length === 5) break;
    byId.delete(agent.id);
  }
  return result;
}

// Resolve all selection details from the window's current authenticated reader.
// The native event carries an opaque key and cannot choose a server or a workspace.
export async function verifyRecentAgent(
  engine: Pick<Engine, "call">,
  workspace: string,
  reader: string,
  target: RecentAgent,
  signal: AbortSignal,
) {
  const opts = { workspace, signal };
  const me = await engine.call("people.me", {}, opts);
  if (readerKey(me) !== reader || !canAskFromTray(me, workspace)) return false;
  const [spaces, agents, chat] = await Promise.all([
    engine.call("workspaces.list", {}, { signal }),
    engine.call("agents.list", {}, opts),
    engine.call("conversations.get", { id: target.chat }, opts),
  ]);
  if (
    !spaces.some((space) => space.id === workspace && space.state === "active") ||
    !agents.some((agent) => agent.id === target.agent && eligible(agent, me, workspace)) ||
    chat.id !== target.chat ||
    chat.agent_ids[0] !== target.agent ||
    !recentChat(chat, workspace)
  )
    return false;
  // This is a normal read, without advancing the read position or sending anything.
  await engine.call("messages.list", { conversation_id: chat.id, limit: 1 }, opts);
  const current = await engine.call("people.me", {}, opts);
  return (
    !signal.aborted &&
    readerKey(current) === reader &&
    canAskFromTray(current, workspace) &&
    agentAccess(current, [target.agent], "chat")
  );
}
