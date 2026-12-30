import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useMemo } from "react";
import type { Actor } from "@/contracts";
import { type Agent, type Sender, useEngine, useStatus, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Avatar, initials } from "@/kit";
import { avatarColours } from "@/kit/avatar";
import { contrast, palettePattern } from "@/kit/palette";
import { agentName, cleanName } from "./names";
import { useMay } from "@/shell/role";
import { pictureUrl } from "./portrait-pixels";

/** Everyone on the team, put-away ones included so old conversations keep their names. */
export function useAgents() {
  const q = useOp("agents.list", { include_archived: true });
  return useMemo(() => {
    const all = q.data ?? [];
    const byId = new Map(all.map((a) => [a.id, a]));
    return {
      query: q,
      byId,
      /** The ones to choose from. */
      team: all.filter((a) => a.state !== "archived" && !a.hidden),
      lead: all.find((a) => a.lead),
    };
  }, [q]);
}

/** Pick the same fallback across workspaces and themes. An explicit colour or picture wins. */
export function identityColour(id: string) {
  let value = 0;
  for (const c of id) value = (Math.imul(value, 31) + c.charCodeAt(0)) >>> 0;
  return avatarColours[value % avatarColours.length]!.hex;
}

export function Face({ agent, size = 28 }: { agent: Agent | undefined; size?: number }) {
  const workspace = useWorkspace();
  if (!agent || agent.workspace_id !== workspace.id) return <Avatar name="?" size={size} />;
  const name = cleanName(agent.name) || "?";
  const color = agent.avatar?.color || (agent.lead ? "#0b7a45" : identityColour(agent.id));
  const custom = palettePattern.test(color) && !avatarColours.some((c) => c.hex === color.toLowerCase());
  const fallback =
    custom && !agent.avatar?.icon?.startsWith("file:") ? (
      <span
        aria-hidden
        className="grid shrink-0 select-none place-items-center rounded-[28%] font-medium"
        style={{
          width: size,
          height: size,
          fontSize: size * 0.38,
          backgroundColor: color,
          color: contrast(color, "#000000") > contrast(color, "#ffffff") ? "#000" : "#fff",
        }}
      >
        {initials(name)}
      </span>
    ) : (
      <Avatar name={name} icon={agent.avatar?.icon} color={color} size={size} />
    );
  return agent.portrait ? (
    <Picture id={agent.id} revision={agent.portrait} size={size}>
      {fallback}
    </Picture>
  ) : (
    fallback
  );
}

/** One decoded copy for every appearance of the same revision. EngineProvider
 * owns each server's cache. Never keep an old face during an access refresh. */
function Picture({
  id,
  revision,
  size,
  children,
}: {
  id: string;
  revision: string;
  size: number;
  children: ReactNode;
}) {
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const status = useStatus();
  const me = useOp("people.me", {});
  const available = useHas("agents.portrait");
  const mayRead = useMay("agents.portrait");
  const allowed = me.data && (!me.data.workspaces || me.data.workspaces.includes(workspace)) && mayRead;
  const ready = Boolean(available && allowed && !me.isError && !me.isFetching && status.state === "online");
  const q = useQuery({
    queryKey: ["agents.portrait", workspace, id, revision, me.data?.role, me.data?.device_id],
    enabled: ready,
    gcTime: 0,
    queryFn: async ({ signal }) =>
      pictureUrl(
        await engine.call("agents.portrait", { id, revision }, { signal, workspace, repeatable: true }),
      ),
  });
  if (!ready) return <Avatar name="?" size={size} />;
  if (q.isError || q.isFetching) return children;
  return q.data ? (
    <img alt="" className="shrink-0 rounded-[28%] bg-wash" width={size} height={size} src={q.data} />
  ) : (
    children
  );
}

/** Only the devices allowed into this workspace. Older engines expose the list to owners alone. */
export function usePeople(refresh = false) {
  const ws = useWorkspace();
  const me = useOp("people.me", {}).data;
  const has = useHas("people.list");
  const every = refresh ? 60_000 : undefined;
  const people = useOp("people.list", {}, { topics: ["devices"], every });
  const devices = useOp("devices.list", {}, { enabled: !has && me?.role === "owner", every });
  const list = useMemo(
    () =>
      has
        ? people.data
        : devices.data
            ?.filter(
              (d) => d.role !== "owner" && !d.revoked_at && (!d.workspaces || d.workspaces.includes(ws.id)),
            )
            .map((d) => ({ device_id: d.id, name: d.name, role: d.role })),
    [has, people.data, devices.data, ws.id],
  );
  const mine = (a: Actor | Sender) =>
    a.kind === "owner"
      ? me?.role === "owner"
      : a.kind === "person" &&
        !a.device_id.startsWith("author_") &&
        Boolean(me?.device_id) &&
        me?.device_id === a.device_id;
  // An explicitly linked screen shares read status, not queue or editing rights.
  const member = (id: string, showDevice = true) => {
    if (id.startsWith("author_")) return t("Earlier writer · name unavailable");
    if (has && people.data?.some((p) => p.device_id === id && p.linked)) return t("You");
    const found = list?.find((p) => p.device_id === id);
    const name = found?.name.trim();
    if (!showDevice) return name || t("Teammate");
    return !name
      ? t("Teammate {id}", { id: id.slice(-6) })
      : list?.some((p) => p.device_id !== id && p.name.trim() === name)
        ? name + " · " + id.slice(-6)
        : name;
  };
  return { me, mine, member, list, error: has ? people.error : devices.error };
}

/** Who did or said something, in words. */
export function useWho({ showDevice = true } = {}) {
  const { byId } = useAgents();
  const { mine, member, me } = usePeople();
  return {
    byId,
    mine,
    self: me?.role === "owner" ? "owner" : me?.device_id,
    /** `asking`: where a decision is asked for, an agent always says it is one. */
    actor: (a: Actor | Sender, { asking = false } = {}): string => {
      switch (a.kind) {
        case "owner":
          return mine(a) ? t("You") : t("Workspace owner");
        case "agent":
          return agentName(byId.get(a.agent_id), { always: asking });
        case "workflow":
          return t("A workflow");
        case "person":
          return mine(a) ? t("You") : member(a.device_id, showDevice);
        default:
          return "Chausar";
      }
    },
    agentOf: (a: Actor | Sender): Agent | undefined =>
      a.kind === "agent" ? byId.get(a.agent_id) : undefined,
  };
}
