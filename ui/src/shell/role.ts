import type { AgentLevel, Conversation, Me, Role } from "@/contracts";
import { type OpName, useOp, useStatus } from "@/engine";

function useMe(): Me | undefined {
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  return online && !me.error ? me.data : undefined;
}

/** Keep an existing local edit mounted through an engine restart. Never authorize
 * an operation from this hint. The engine checks every write after reconnect. */
export function useHostDraft(): boolean {
  const status = useStatus();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  return status.state === "connecting" && !me.error && me.data?.host_owner === true;
}

/** What the person at this device may do (`people.me`). Undefined until the engine answers. */
export function useRole(): Role | undefined {
  return useMe()?.role;
}

/**
 * Whether this device is the owner's. Until it is known this is undefined, and nothing is offered
 * that might fail. A teammate gets false, and screens show what is the owner's as text.
 */
export function useOwner(): boolean | undefined {
  const role = useRole();
  return role === undefined ? undefined : role === "owner";
}

/**
 * Whether this device may call an operation, as the engine answers it in `people.me`: the owner may
 * call everything, anyone else what is in `may`. False until it is known. One in the list can still
 * be refused for what a particular call would do (an agent's instructions changed, a budget raised):
 * screens check those themselves.
 */
export function may(me: Me | undefined, op: string): boolean {
  if (!me) return false;
  return me.role === "owner" || !me.may || me.may.includes(op);
}
export function useMay(op: OpName): boolean {
  return may(useMe(), op);
}
/** The same for several operations at once: `const can = useCan(); can("messages.pin")`. */
export function useCan(): (op: string) => boolean {
  const me = useMe();
  return (op) => may(me, op);
}

/** The device role also needs to allow the operation. Check each agent it will touch. */
export function useAgentAccess() {
  const me = useMe();
  return (ids: readonly string[], need: "view" | "chat" | "manage") => agentAccess(me, ids, need);
}

export function agentAccess(me: Me | undefined, ids: readonly string[], need: "view" | "chat" | "manage") {
  if (!me) return false;
  const agents = me.agents;
  if (!agents) return true;
  return ids.length > 0 && ids.every((id) => allows(agents[id] ?? "none", need));
}

const levels = { none: 0, view: 1, chat: 2, manage: 3 };
const allows = (have: AgentLevel, need: AgentLevel) => levels[have] >= levels[need];

/** The engine also counts the agents who previously participated in this chat. */
export function useConversationAccess(chat?: Conversation) {
  const access = useAgentAccess();
  return (need: "chat" | "manage") =>
    chat !== undefined &&
    access(chat.agent_ids, need) &&
    (chat.agent_access == null || allows(chat.agent_access, need));
}
