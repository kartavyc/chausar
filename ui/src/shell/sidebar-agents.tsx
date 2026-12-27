import { Bot, ChevronRight, Ellipsis, ListFilter, MessageSquare, MessageSquarePlus } from "lucide-react";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Agent } from "@/contracts";
import { asError, useCurrentServer, useEngine, useHas, useHasAll, useStatus, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { Face, useAgents } from "@/features/agents/use-agents";
import { getChatAgentFilter, subscribeChatAgentFilter } from "@/features/chat/chat-filter";
import { t } from "@/i18n";
import { ContextMenu, Dot, Menu, Tip, cx, toastError, useStore, type MenuItem, type Store } from "@/kit";
import {
  compactAgents,
  groupAgentsByFolder,
  agentConversations,
  type AgentFolderGroup,
} from "./agent-folders";
import { pickAgentChat } from "./agent-attention";
import { useAsleep } from "./asleep";
import { ui } from "./layout";
import { useCan, useOwner } from "./role";
import { go, match, usePlace } from "./router";
import { AgentRow, FOLDER_LIMIT, FolderGroup } from "./sidebar-agent-rows";

export type SidebarGroups = { agents: boolean; run: boolean; setup: boolean };

const RAIL_LIMIT = 4;

/** Compact coworker navigation in the sidebar, grouped by collapsible folders. */
export function SidebarAgents({ rail, folded }: { rail: boolean; folded: Store<SidebarGroups> }) {
  const online = useStatus().state === "online";
  const hasAgents = useHas("agents.list");
  const can = useCan();
  const server = useCurrentServer();
  const workspace = useWorkspace();
  if (!online || !hasAgents || !can("agents.list")) return null;
  return (
    <WorkspaceAgents
      key={`${server.id}:${workspace.id}`}
      rail={rail}
      folded={folded}
      serverId={server.id}
      workspaceId={workspace.id}
    />
  );
}

function useActiveAgentId(serverId: string, workspaceId: string): string | undefined {
  const { path, query } = usePlace();
  const [, bump] = useState(0);
  useEffect(() => subscribeChatAgentFilter(() => bump((n) => n + 1)), []);
  if (path === "/chat/new") {
    const withParam = query.get("with");
    if (withParam && !withParam.includes(",")) return withParam;
  }
  if (path === "/chat" || path.startsWith("/chat/")) {
    const fromQuery = query.get("agent");
    if (fromQuery) return fromQuery;
    const fromFilter = getChatAgentFilter(serverId, workspaceId);
    if (fromFilter) return fromFilter;
  }
  if (path.startsWith("/agents/")) {
    const id = decodeURIComponent(path.slice("/agents/".length).split("/")[0] ?? "");
    if (id && id !== "known") return id;
  }
  return undefined;
}

function CollapsedAgentsMenu({
  ungrouped,
  folders,
  onPick,
  trigger,
}: {
  ungrouped: Agent[];
  folders: AgentFolderGroup[];
  onPick: (agent: Agent) => void;
  trigger: ReactNode;
}) {
  const items: MenuItem[] = [];
  for (const agent of ungrouped) {
    items.push({
      label: agentName(agent),
      hint: agent.unread > 0 ? t("{n} unread", { n: agent.unread }) : undefined,
      onSelect: () => onPick(agent),
    });
  }
  for (const group of folders) {
    if (items.length > 0) items.push("separator");
    items.push({ heading: group.folder });
    for (const agent of group.agents) {
      items.push({
        label: agentName(agent),
        hint: agent.unread > 0 ? t("{n} unread", { n: agent.unread }) : undefined,
        onSelect: () => onPick(agent),
      });
    }
  }
  return <Menu align="start" side="right" label={t("Your agents")} items={items} trigger={trigger} />;
}

function WorkspaceAgents({
  rail,
  folded,
  serverId,
  workspaceId,
}: {
  rail: boolean;
  folded: Store<SidebarGroups>;
  serverId: string;
  workspaceId: string;
}) {
  const engine = useEngine();
  const can = useCan();
  const asleep = useAsleep();
  const { query } = useAgents();
  const closed = useStore(folded, (s) => s.agents === true) && !rail;
  const activeId = useActiveAgentId(serverId, workspaceId);
  const place = usePlace();
  const owner = useOwner();
  const canReadRuns = useHas("runs.list") && can("runs.list");
  const canReadTabs = useHasAll(["browser.tabs", "activity.states", "runs.calls"]) && !!owner && canReadRuns;
  const canReadChats = useHas("conversations.list") && can("conversations.list");
  const canStartChat =
    useHasAll(["conversations.create", "messages.send"]) &&
    can("conversations.create") &&
    can("messages.send");
  const canOpenProfile = useHas("agents.get") && can("agents.get");

  // Keep per-folder collapse state in memory only so private folder names never touch storage.
  const [closedFolders, setClosedFolders] = useState<Record<string, boolean>>({});
  const [expandedLists, setExpandedLists] = useState<Record<string, boolean>>({});
  const [openingId, setOpeningId] = useState<string | null>(null);
  const controllerRef = useRef<AbortController | null>(null);
  // Changing the main chat or its visible panel cancels a pending selection.
  useLayoutEffect(() => () => controllerRef.current?.abort(), [place]);

  const { ungrouped, folders } = groupAgentsByFolder(query.data ?? [], workspaceId);
  const visible = [...ungrouped, ...folders.flatMap((g) => g.agents)];
  if (!visible.length) return null;

  const navigate = (to: string) => {
    ui.set((v) => ({ ...v, nav: false }));
    go(to);
  };

  async function openAgentChat(agent: Agent, latestOnly = false) {
    if (controllerRef.current) return;
    if (!canReadChats) {
      if (canStartChat) navigate(`/chat/new?with=${encodeURIComponent(agent.id)}`);
      else if (canOpenProfile) navigate(`/agents/${encodeURIComponent(agent.id)}`);
      return;
    }
    controllerRef.current = new AbortController();
    const { signal } = controllerRef.current;
    setOpeningId(agent.id);
    try {
      const list = await engine.call(
        "conversations.list",
        { agent_id: agent.id, limit: 1000 },
        { workspace: workspaceId, repeatable: true, signal },
      );
      if (signal.aborted) return;
      const panel = place.query.get("panel");
      const target = latestOnly
        ? agentConversations(list, workspaceId, agent.id)[0]
        : await pickAgentChat(engine, list, {
            workspace: workspaceId,
            agent: agent.id,
            active: activeId,
            main: match("/chat/:id", place.path)?.id,
            beside: panel?.startsWith("conversation:") ? panel.slice("conversation:".length) : undefined,
            canReadRuns,
            canReadTabs,
            signal,
          });
      if (signal.aborted) return;
      if (target === null) {
        ui.set((v) => ({ ...v, nav: false }));
      } else if (target) {
        navigate(`/chat/${encodeURIComponent(target.id)}`);
      } else if (canStartChat) {
        navigate(`/chat/new?with=${encodeURIComponent(agent.id)}`);
      } else {
        navigate(`/chat?agent=${encodeURIComponent(agent.id)}`);
      }
    } catch (err) {
      if (!signal.aborted) toastError(asError(err));
    } finally {
      controllerRef.current = null;
      setOpeningId(null);
    }
  }

  const handleOpen = (agent: Agent) => {
    void openAgentChat(agent);
  };

  const menuFor = (agent: Agent): MenuItem[] => [
    canReadChats && {
      label: t("Latest chat"),
      icon: MessageSquare,
      disabled: openingId !== null,
      onSelect: () => void openAgentChat(agent, true),
    },
    canStartChat && {
      label: t("New conversation"),
      icon: MessageSquarePlus,
      onSelect: () => navigate(`/chat/new?with=${encodeURIComponent(agent.id)}`),
    },
    canReadChats && {
      label: t("Show chats"),
      icon: ListFilter,
      onSelect: () => navigate(`/chat?agent=${encodeURIComponent(agent.id)}`),
    },
    "separator",
    canOpenProfile && {
      label: t("Agent details"),
      icon: Bot,
      onSelect: () => navigate(`/agents/${encodeURIComponent(agent.id)}`),
    },
  ];

  if (rail) {
    const railAgents = compactAgents(visible, RAIL_LIMIT, activeId).shown.slice(0, RAIL_LIMIT);
    const hasMore = visible.length > railAgents.length;
    return (
      <section aria-label={t("Your agents")} className="mt-4 [@media(max-height:780px)]:mt-1">
        <div className="flex h-7 items-center [@media(max-height:780px)_and_(pointer:fine)]:h-6">
          <span className="mx-auto h-px w-5 bg-line-strong" aria-hidden />
        </div>
        <ul className="flex flex-col gap-px">
          {railAgents.map((agent) => {
            const name = agentName(agent);
            const active = activeId === agent.id;
            const working = !asleep && agent.state === "active" && agent.activity === "working";
            const waiting = !asleep && agent.state === "active" && agent.activity === "waiting";
            return (
              <li key={agent.id} className="relative">
                <ContextMenu items={menuFor(agent)}>
                  <span className="block">
                    <Tip text={name} side="right">
                      <button
                        type="button"
                        aria-label={name}
                        aria-busy={openingId === agent.id || undefined}
                        onClick={() => void openAgentChat(agent)}
                        className={cx(
                          "relative flex h-[2.125rem] w-full items-center justify-center rounded-lg transition-colors touch:h-11 [@media(max-height:780px)_and_(pointer:fine)]:h-[1.75rem]",
                          active ? "bg-surface shadow-sm ring-1 ring-inset ring-line" : "hover:bg-hover",
                        )}
                      >
                        <span className={cx("relative shrink-0", agent.state === "paused" && "opacity-55")}>
                          <Face agent={agent} size={20} />
                          {working && (
                            <span
                              aria-hidden
                              className="absolute -bottom-0.5 -right-0.5 size-2 rounded-full bg-accent ring-1 ring-surface"
                            />
                          )}
                        </span>
                        {(agent.unread > 0 || waiting) && <Dot className="absolute right-1.5 top-1.5" />}
                      </button>
                    </Tip>
                  </span>
                </ContextMenu>
              </li>
            );
          })}
          {hasMore && (
            <li className="relative">
              <CollapsedAgentsMenu
                ungrouped={ungrouped}
                folders={folders}
                onPick={handleOpen}
                trigger={
                  <button
                    type="button"
                    aria-label={t("More in {group}", { group: t("Your agents") })}
                    className="relative flex h-[2.125rem] w-full items-center justify-center rounded-lg text-mute hover:bg-hover hover:text-fg touch:h-11 [@media(max-height:780px)_and_(pointer:fine)]:h-[1.75rem]"
                  >
                    <Ellipsis size={17} aria-hidden />
                  </button>
                }
              />
            </li>
          )}
        </ul>
      </section>
    );
  }

  const ungroupedSlice = expandedLists[""]
    ? { shown: ungrouped, hiddenCount: 0 }
    : compactAgents(ungrouped, FOLDER_LIMIT, activeId);
  const activeAgent = closed ? visible.find((a) => a.id === activeId) : undefined;

  return (
    <section aria-label={t("Your agents")} className="mt-4 [@media(max-height:780px)]:mt-1">
      <header className="flex h-7 items-center pr-1 touch:h-10 [@media(max-height:780px)_and_(pointer:fine)]:h-6">
        <h2 className="flex-1 text-sm font-medium text-mute">
          <button
            type="button"
            aria-expanded={!closed}
            onClick={() => folded.set((s) => ({ ...s, agents: !closed }))}
            className="flex h-7 w-full items-center gap-1 rounded-md px-1.5 hover:bg-hover hover:text-fg touch:h-10 [@media(max-height:780px)_and_(pointer:fine)]:h-6"
          >
            <ChevronRight
              size={13}
              aria-hidden
              className={cx("transition-transform", !closed && "rotate-90")}
            />
            {t("Your agents")}
          </button>
        </h2>
        {closed && visible.length > (activeAgent ? 1 : 0) && (
          <CollapsedAgentsMenu
            ungrouped={ungrouped}
            folders={folders}
            onPick={handleOpen}
            trigger={
              <button
                type="button"
                aria-label={t("More in {group}", { group: t("Your agents") })}
                className="inline-flex h-6 items-center gap-1 rounded-md px-1.5 text-sm font-medium text-fg2 hover:bg-press hover:text-fg touch:h-10"
              >
                {t("More")} <Ellipsis size={13} aria-hidden />
              </button>
            }
          />
        )}
      </header>
      {closed ? (
        activeAgent && (
          <ul className="flex flex-col gap-px">
            <AgentRow
              agent={activeAgent}
              active
              asleep={asleep}
              busy={openingId === activeAgent.id}
              canStartChat={canStartChat}
              menu={menuFor(activeAgent)}
              onOpen={() => void openAgentChat(activeAgent)}
              onNewChat={() => navigate(`/chat/new?with=${encodeURIComponent(activeAgent.id)}`)}
            />
          </ul>
        )
      ) : (
        <div className="flex flex-col gap-1">
          {ungroupedSlice.shown.length > 0 && (
            <ul className="flex flex-col gap-px">
              {ungroupedSlice.shown.map((agent) => (
                <AgentRow
                  key={agent.id}
                  agent={agent}
                  active={activeId === agent.id}
                  asleep={asleep}
                  busy={openingId === agent.id}
                  canStartChat={canStartChat}
                  menu={menuFor(agent)}
                  onOpen={() => void openAgentChat(agent)}
                  onNewChat={() => navigate(`/chat/new?with=${encodeURIComponent(agent.id)}`)}
                />
              ))}
              {(ungroupedSlice.hiddenCount > 0 || expandedLists[""]) && ungrouped.length > FOLDER_LIMIT && (
                <li>
                  <button
                    type="button"
                    onClick={() => setExpandedLists((m) => ({ ...m, "": !m[""] }))}
                    className="flex h-7 w-full items-center rounded-md px-2.5 text-left text-xs font-medium text-mute hover:bg-hover hover:text-fg touch:h-10"
                  >
                    {expandedLists[""]
                      ? t("Show less")
                      : t("Show {n} more", { n: ungroupedSlice.hiddenCount })}
                  </button>
                </li>
              )}
            </ul>
          )}
          {folders.map((group) => (
            <FolderGroup
              key={group.folder}
              group={group}
              closed={closedFolders[group.folder] === true}
              expanded={expandedLists[group.folder] === true}
              activeId={activeId}
              asleep={asleep}
              openingId={openingId}
              canStartChat={canStartChat}
              menuFor={menuFor}
              onToggle={() =>
                setClosedFolders((m) => ({ ...m, [group.folder]: !(m[group.folder] === true) }))
              }
              onToggleMore={() =>
                setExpandedLists((m) => ({ ...m, [group.folder]: !(m[group.folder] === true) }))
              }
              onOpen={handleOpen}
              onNewChat={(agent) => navigate(`/chat/new?with=${encodeURIComponent(agent.id)}`)}
            />
          ))}
        </div>
      )}
    </section>
  );
}
