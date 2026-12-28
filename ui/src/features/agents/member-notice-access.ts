import { type Agent, useHasAll, useOp, useStatus } from "@/engine";
import { agentAccess, may } from "@/shell/role";

export const readNoticePreference = "agents.notification_preference";
export const saveNoticePreference = "agents.set_notification_preference";

export function agentNoticesMuted(agent?: Agent) {
  return (agent?.reader_notify ?? agent?.notify) === "nothing";
}

export function memberNoticeAgent(agent: Agent) {
  return !agent.hidden && agent.state !== "archived";
}

export function useMemberNoticeAccess() {
  const online = useStatus().state === "online";
  const supported = useHasAll([readNoticePreference, saveNoticePreference]);
  const query = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const me = online && supported && !query.error ? query.data : undefined;
  return (id: string) =>
    me?.role === "member" &&
    may(me, "agents.get") &&
    may(me, readNoticePreference) &&
    may(me, saveNoticePreference) &&
    agentAccess(me, [id], "view");
}
