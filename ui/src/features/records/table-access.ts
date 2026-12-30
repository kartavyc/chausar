import { agentName, cleanName, skeleton } from "@/features/agents/names";
import { t } from "@/i18n";
import { type Agent, useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { agentAccess } from "@/shell/role";

/** A new reader or workspace must never inherit a pending sharing review. */
export function useTableAccess(id: string) {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const has = useHasAll(["objects.types", "objects.get", "objects.query", "agents.list"]);
  const reader = me.data;
  return online &&
    has &&
    !me.error &&
    !me.isFetching &&
    reader?.role === "owner" &&
    !reader.device_id &&
    (!reader.workspaces || reader.workspaces.includes(workspace)) &&
    agentAccess(reader, [id], "manage")
    ? JSON.stringify([server.id, server.url, workspace, reader.device_id, id])
    : undefined;
}

export function tablePath(id: string, name?: string) {
  return (
    "/agents/" + encodeURIComponent(id) + "?tab=tables" + (name ? "&table=" + encodeURIComponent(name) : "")
  );
}

/** Include archived namesakes. Keep the same identifying details in the
 * picker, the confirmation and the recipient's list. */
export function tableAgentLabels(team: Agent[]) {
  const labels = new Map<string, string>();
  const groups = new Map<string, Agent[]>();
  for (const agent of team) {
    const name = agentName(agent);
    labels.set(agent.id, name);
    const key = skeleton(name);
    const group = groups.get(key) ?? [];
    group.push(agent);
    groups.set(key, group);
  }
  for (const group of groups.values()) {
    if (group.length < 2) continue;
    const unique = new Set(group.map((a) => a.id.slice(-6))).size === group.length;
    for (const a of group) {
      labels.set(
        a.id,
        [labels.get(a.id), cleanName(a.role), unique ? a.id.slice(-6) : a.id].filter(Boolean).join(" · "),
      );
    }
  }
  return (id: string) => labels.get(id) ?? t("Agent no longer here") + " · " + id.slice(-8);
}
