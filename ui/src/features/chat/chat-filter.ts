/**
 * In-memory conversation list agent filter scoped to one server and workspace.
 * Never persisted to browser storage so agent IDs or filter choices never leak across visits.
 */
type Scope = { serverId: string; workspaceId: string; agentId: string | null };

let current: Scope = { serverId: "", workspaceId: "", agentId: null };
const listeners = new Set<() => void>();

function notify() {
  for (const listener of listeners) listener();
}

export function getChatAgentFilter(serverId: string, workspaceId: string): string | null {
  if (current.serverId !== serverId || current.workspaceId !== workspaceId) return null;
  return current.agentId;
}

export function setChatAgentFilter(serverId: string, workspaceId: string, agentId: string | null) {
  const normalized = agentId?.trim() || null;
  if (current.serverId === serverId && current.workspaceId === workspaceId && current.agentId === normalized)
    return;
  current = { serverId, workspaceId, agentId: normalized };
  notify();
}

export function clearChatAgentFilter() {
  if (!current.agentId) return;
  current = { serverId: "", workspaceId: "", agentId: null };
  notify();
}

export function subscribeChatAgentFilter(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
