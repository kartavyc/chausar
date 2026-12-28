import { Copy, SquareCode } from "lucide-react";
import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import type { Agent, Me } from "@/contracts";
import { useHasAll } from "@/engine";
import { canCopyAgentId, copyAgentId } from "@/features/agents/agent-id";
import { CopyAgent } from "@/features/agents/copy-agent";
import { useCopyChatLink } from "@/features/chat/copy-chat-link";
import { t } from "@/i18n";
import type { MenuItem } from "@/kit";
import { agentAccess } from "./role";

type Scope = { workspace: string; agents: ReadonlyMap<string, Agent>; reader: Me; supportsCopy: boolean };

function visibleAgent(scope: Scope | undefined, target: Agent) {
  if (!scope || scope.workspace !== target.workspace_id) return undefined;
  const a = scope.agents.get(target.id);
  if (
    a?.id === target.id &&
    a.workspace_id === scope.workspace &&
    a.state !== "archived" &&
    !a.hidden &&
    (!scope.reader.workspaces || scope.reader.workspaces.includes(scope.workspace)) &&
    agentAccess(scope.reader, [a.id], "view")
  )
    return a;
}

function copySource(scope: Scope | undefined, target: Agent) {
  return scope?.supportsCopy &&
    scope.reader.role === "owner" &&
    agentAccess(scope.reader, [target.id], "manage")
    ? visibleAgent(scope, target)
    : undefined;
}

export function sidebarAgentIdentityItems(
  target: Agent,
  scope: Scope,
  current: () => Scope | undefined,
  review: (agent: Agent) => void,
): MenuItem[] {
  return [
    !!copySource(scope, target) && {
      label: t("Make a copy"),
      icon: Copy,
      onSelect: () => {
        const agent = copySource(current(), target);
        if (agent) review(agent);
      },
    },
    !!visibleAgent(scope, target) &&
      canCopyAgentId() && {
        label: t("Copy agent ID"),
        icon: SquareCode,
        onSelect: () => void copyAgentId(target.id, () => !!visibleAgent(current(), target)),
      },
  ];
}

export function useSidebarAgentIdentity(workspace: string, reader: Me, agents: Agent[]) {
  const supportsCopy = useHasAll(["agents.get", "agents.duplicate"]);
  const supportsLink = useHasAll(["agents.get", "workspaces.list"]);
  const copyLink = useCopyChatLink();
  const byId = useMemo(() => new Map(agents.map((a) => [a.id, a])), [agents]);
  const scope = useMemo(
    () => ({ workspace, reader, agents: byId, supportsCopy }),
    [workspace, reader, byId, supportsCopy],
  );
  const live = useRef<Scope | undefined>(undefined);
  useLayoutEffect(() => {
    live.current = scope;
    return () => {
      live.current = undefined;
    };
  }, [scope]);
  const [copying, setCopying] = useState<{ source: Agent; returnTo: RefObject<HTMLElement | null> }>();
  const source = copying && copySource(scope, copying.source);
  if (copying && !source) setCopying(undefined);
  return {
    items: (agent: Agent, returnTo: RefObject<HTMLElement | null>): MenuItem[] => [
      ...(supportsLink && visibleAgent(scope, agent)
        ? copyLink(agent.id, undefined, () => !!visibleAgent(live.current, agent))
        : []),
      ...sidebarAgentIdentityItems(
        agent,
        scope,
        () => live.current,
        (source) => setCopying({ source, returnTo }),
      ),
    ],
    dialog: copying && source && (
      <CopyAgent
        key={source.id}
        agent={source}
        returnTo={copying.returnTo}
        close={() => setCopying(undefined)}
        stayOnPage
      />
    ),
  };
}
