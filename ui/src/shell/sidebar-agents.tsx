import { useQuery } from "@tanstack/react-query";
import {
  Bot,
  ChevronRight,
  Ellipsis,
  FolderPlus,
  Share2,
  ListFilter,
  MessageSquare,
  MessageSquarePlus,
} from "lucide-react";
import {
  lazy,
  Suspense,
  type RefObject,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { Agent, Me } from "@/contracts";
import {
  asError,
  opQuery,
  useCurrentServer,
  useEngine,
  useHas,
  useHasAll,
  useOp,
  useStatus,
  useWorkspace,
} from "@/engine";
import { agentNoticesMuted } from "@/features/agents/member-notice-access";
import { useAgents } from "@/features/agents/use-agents";
import { getChatAgentFilter, subscribeChatAgentFilter } from "@/features/chat/chat-filter";
import { useDirectDrafts } from "@/features/chat/direct-drafts";
import { useAgentActions } from "@/features/agents/actions";
import { t } from "@/i18n";
import { Menu, Tip, cx, toastError, type MenuItem } from "@/kit";
import { compactAgents, agentConversations } from "./agent-folders";
import { pickAgentChat } from "./agent-attention";
import { useAsleep } from "./asleep";
import { ui } from "./layout";
import { agentAccess, useCan, useOwner } from "./role";
import { go, match, usePlace } from "./router";
import { RailAgentRow, SidebarRows } from "./sidebar-agent-rows";
import { useSidebarAgentChatActions } from "./sidebar-agent-chat-actions";
import { useSidebarAgentIdentity } from "./sidebar-agent-identity";
import { useSidebarAgentNotifications } from "./sidebar-agent-notifications";
import { focusAfterAgentChange, SidebarAgentRecovery } from "./sidebar-agent-recovery";
import { useSidebarFolders } from "./sidebar-folders";
import type { AgentEntry, Entry, SidebarTree } from "./sidebar-tree";

const SubmissionDialog = lazy(async () => ({
  default: (await import("@/features/market/sharing")).SubmissionDialog,
}));
const RAIL_LIMIT = 4;

export function SidebarAgents({ rail }: { rail: boolean }) {
  const online = useStatus().state === "online";
  const hasAgents = useHas("agents.list");
  const can = useCan();
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const reader = me.data;
  if (
    !online ||
    !hasAgents ||
    !can("agents.list") ||
    me.error ||
    !reader ||
    (reader.role !== "owner" && !reader.device_id) ||
    (reader.workspaces && !reader.workspaces.includes(workspace.id))
  )
    return null;
  const scope = JSON.stringify([server.url, workspace.id, reader.role, reader.device_id]);
  return (
    <WorkspaceAgents
      key={JSON.stringify([scope, server.id, reader.agents, reader.may])}
      rail={rail}
      scope={scope}
      serverId={server.id}
      workspaceId={workspace.id}
      reader={reader}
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
  tree,
  onPick,
  menuFor,
  returnTo,
  trigger,
}: {
  tree: SidebarTree;
  onPick: (entry: Entry) => void;
  menuFor: (entry: AgentEntry, ref: RefObject<HTMLElement | null>) => MenuItem[];
  returnTo: RefObject<HTMLElement | null>;
  trigger: ReactNode;
}) {
  const items: MenuItem[] = [];
  const ids: string[] = [];
  function add(rows: Entry[], heading: string) {
    if (!rows.length) return;
    if (items.length) items.push("separator");
    items.push({ heading });
    for (const row of rows) {
      ids.push(row.id);
      items.push({
        label: row.label,
        hint:
          [
            row.kind === "agents" && agentNoticesMuted(row.agent) && t("Agent notifications muted"),
            row.unread > 0 && t("{n} unread", { n: row.unread }),
          ]
            .filter(Boolean)
            .join(" · ") || undefined,
        ...(row.kind === "agents"
          ? {
              items: [
                { label: t("Open chat"), icon: MessageSquare, onSelect: () => onPick(row) },
                ...menuFor(row, returnTo),
              ],
            }
          : { onSelect: () => onPick(row) }),
      });
    }
  }
  add(tree.rows("top"), t("Pinned"));
  for (const section of tree.sections) add(section.rows, section.label);
  for (const folder of tree.folders)
    add(
      tree.rows(folder.id),
      tree
        .path(folder.id)
        .map((f) => f.label)
        .join(" / "),
    );
  return (
    <Menu
      key={JSON.stringify(ids)}
      align="start"
      side="right"
      label={tree.entries.some((e) => e.kind !== "agents") ? t("Your team") : t("Your agents")}
      items={items}
      trigger={trigger}
    />
  );
}

function WorkspaceAgents({
  rail,
  scope,
  serverId,
  workspaceId,
  reader,
}: {
  rail: boolean;
  scope: string;
  serverId: string;
  workspaceId: string;
  reader: Me;
}) {
  const engine = useEngine();
  const can = useCan();
  const asleep = useAsleep();
  const { query } = useAgents();

  const activeId = useActiveAgentId(serverId, workspaceId);
  const place = usePlace();
  const owner = useOwner();
  const canReadRuns = useHas("runs.list") && can("runs.list");
  const canReadTabs = useHasAll(["browser.tabs", "activity.states", "runs.calls"]) && !!owner && canReadRuns;
  const canReadChats = useHas("conversations.list") && can("conversations.list");
  const hasChat = useHasAll(["conversations.create", "messages.send"]);
  const canOpenProfile = useHas("agents.get") && can("agents.get");

  const controls = useAgentActions(false, focusAfterAgentChange);
  const canStartChat = (agent: Agent) => hasChat && controls.allowChat(agent.id);
  const [publishing, publish] = useState<string>();
  const shareOps = ["market.share_preview", "market.submit", "market.submissions"] as const;
  const canShare = useHasAll(shareOps) && owner && shareOps.every(can);
  const memory = useDirectDrafts();
  const workspace = useWorkspace();
  const directOps = ["direct.people", "direct.send"] as const;
  const direct =
    useHasAll(directOps) &&
    directOps.every(can) &&
    workspace.kind === "business" &&
    workspace.state === "active";
  const directory = useQuery({
    ...opQuery(engine, workspaceId, "direct.people", {}, ["devices", "workspaces"]),
    enabled: direct,
    refetchOnMount: "always",
    refetchInterval: 10_000,
  });
  const channels =
    useHasAll(["conversations.get", "messages.list"]) &&
    canReadChats &&
    can("conversations.get") &&
    can("messages.list");
  // Drop previews and direct conversations before the sidebar query can retain them.
  const list = opQuery(engine, workspaceId, "conversations.list", { limit: 1000 }, ["devices", "workspaces"]);
  const chats = useQuery({
    ...list,
    queryKey: [...list.queryKey, "sidebar", scope, reader.agents],
    enabled: channels,
    gcTime: 0,
    refetchOnMount: "always",
    queryFn: async ({ signal }) =>
      (await list.queryFn({ signal }))
        .filter((c) => c.workspace_id === workspaceId && c.kind === "group" && c.state !== "archived")
        .map(({ id, workspace_id, kind, state, title, pinned, unread }) => ({
          id,
          workspace_id,
          kind,
          state,
          title,
          pinned,
          unread,
        })),
  });
  const agents = useMemo(
    () =>
      query.error
        ? []
        : (query.data ?? []).filter(
            (a) => a.workspace_id === workspaceId && agentAccess(reader, [a.id], "view"),
          ),
    [query.data, query.error, reader, workspaceId],
  );
  const org = useSidebarFolders(
    scope,
    workspaceId,
    agents,
    channels && !chats.error && chats.isFetchedAfterMount ? (chats.data ?? []) : [],
    direct && !directory.error && directory.isFetchedAfterMount ? directory.data : undefined,
  );
  const { tree } = org;
  const title = tree.entries.some((e) => e.kind !== "agents")
    ? t("Your team")
    : window.__CHAUSAR__
      ? t("Chat shortcuts")
      : t("Your agents");
  const closed = org.closed("all") && !rail;
  const overflow = useRef<HTMLButtonElement>(null);
  const [openingId, setOpeningId] = useState<string | null>(null);
  const controllerRef = useRef<AbortController | null>(null);
  // Changing the main chat or its visible panel cancels a pending selection.
  useLayoutEffect(() => () => controllerRef.current?.abort(), [place]);

  const agentEntries = [...tree.rows("top"), ...tree.below("")].filter((e) => e.kind === "agents");
  const visible = agentEntries.map((e) => e.agent);
  const chatActions = useSidebarAgentChatActions({ agents: visible, canStartChat, asleep });
  const identity = useSidebarAgentIdentity(workspaceId, reader, agents);
  const notificationItem = useSidebarAgentNotifications(workspaceId, reader);
  const recoverable = owner && canOpenProfile && agents.some((a) => a.hidden || a.state === "archived");
  if (!tree.entries.length && !tree.folders.length && !recoverable) return null;
  const recovery = recoverable && <SidebarAgentRecovery agents={agents} controls={controls} rail={rail} />;

  const navigate = (to: string) => {
    ui.set((v) => ({ ...v, nav: false }));
    go(to);
  };

  async function openAgentChat(agent: Agent, latestOnly = false) {
    if (controllerRef.current) return;
    if (!canReadChats) {
      if (canStartChat(agent)) navigate(`/chat/new?with=${encodeURIComponent(agent.id)}`);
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
      } else if (canStartChat(agent)) {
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

  const handleOpen = (entry: Entry) => {
    if (entry.kind === "agents") void openAgentChat(entry.agent);
    else if (entry.kind === "channels") navigate("/chat/" + encodeURIComponent(entry.chat));
    else {
      memory.choose({ me: entry.me, peer: entry.peer });
      navigate("/chat/people");
    }
  };

  const menuFor = (entry: AgentEntry, ref: RefObject<HTMLElement | null>): MenuItem[] => {
    const { agent } = entry;
    const parent = tree.parent(entry.id);
    const siblings =
      tree.pin(entry.id) === "top"
        ? tree.rows("top")
        : parent
          ? tree.rows(parent)
          : (tree.sections.find((section) => section.id === entry.kind)?.rows ?? []);
    return [
      canReadChats && {
        label: t("Latest chat"),
        icon: MessageSquare,
        disabled: openingId !== null,
        onSelect: () => void openAgentChat(agent, true),
      },
      canStartChat(agent) && {
        label: t("New conversation"),
        icon: MessageSquarePlus,
        onSelect: () => navigate(`/chat/new?with=${encodeURIComponent(agent.id)}`),
      },
      ...chatActions.items(agent, ref),
      notificationItem(agent),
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
      ...identity.items(agent, ref),
      {
        label: t("More"),
        icon: Ellipsis,
        items: [
          ...controls.actions(agent, () => ref, "sidebar"),
          canShare &&
            !agent.lead && {
              label: t("Submit to Marketplace"),
              icon: Share2,
              onSelect: () => publish(agent.id),
            },
        ],
      },
      "separator",
      ...org.entryMenu(entry, siblings),
    ];
  };
  const panels = (
    <>
      {chatActions.dialog}
      {identity.dialog}
      {controls.panels}
      {org.dialog}
      {publishing && canShare && visible.some((a) => a.id === publishing) && (
        <Suspense>
          <SubmissionDialog agent={publishing} close={() => publish(undefined)} />
        </Suspense>
      )}
    </>
  );
  if (rail) {
    const railAgents = new Set(compactAgents(visible, RAIL_LIMIT, activeId).shown.slice(0, RAIL_LIMIT));
    const rows = agentEntries.filter((entry) => railAgents.has(entry.agent));
    const hasMore = tree.entries.length > railAgents.size;
    return (
      <section aria-label={title} className="mt-4 [@media(max-height:780px)]:mt-1">
        <div className="flex h-7 items-center [@media(max-height:780px)_and_(pointer:fine)]:h-6">
          <span className="mx-auto h-px w-5 bg-line-strong" aria-hidden />
        </div>
        <ul className="flex flex-col gap-px">
          {rows.map((entry) => (
            <RailAgentRow
              key={entry.id}
              entry={entry}
              active={activeId === entry.agent.id}
              busy={openingId === entry.agent.id}
              asleep={asleep}
              onOpen={() => handleOpen(entry)}
              menuFor={menuFor}
            />
          ))}
          {hasMore && (
            <li className="relative">
              <CollapsedAgentsMenu
                tree={tree}
                onPick={handleOpen}
                menuFor={menuFor}
                returnTo={overflow}
                trigger={
                  <button
                    ref={overflow}
                    type="button"
                    aria-label={t("More in {group}", { group: title })}
                    className="relative flex h-[2.125rem] w-full items-center justify-center rounded-lg text-mute hover:bg-hover hover:text-fg touch:h-11 [@media(max-height:780px)_and_(pointer:fine)]:h-[1.75rem]"
                  >
                    <Ellipsis size={17} aria-hidden />
                  </button>
                }
              />
            </li>
          )}
        </ul>
        {recovery}
        {panels}
      </section>
    );
  }

  return (
    <section aria-label={title} className="mt-4 [@media(max-height:780px)]:mt-1">
      <header className="flex h-7 items-center pr-1 touch:h-10 [@media(max-height:780px)_and_(pointer:fine)]:h-6">
        <h2 className="min-w-0 flex-1 text-sm font-medium text-mute">
          <button
            type="button"
            aria-expanded={!closed}
            onClick={() => org.toggle("all")}
            className="flex h-7 w-full items-center gap-1 rounded-md px-1.5 hover:bg-hover hover:text-fg touch:h-10 [@media(max-height:780px)_and_(pointer:fine)]:h-6"
          >
            <ChevronRight
              size={13}
              aria-hidden
              className={cx("shrink-0 transition-transform", !closed && "rotate-90")}
            />
            <span className="truncate">{title}</span>
          </button>
        </h2>
        {closed && (
          <CollapsedAgentsMenu
            tree={tree}
            onPick={handleOpen}
            menuFor={menuFor}
            returnTo={overflow}
            trigger={
              <button
                ref={overflow}
                type="button"
                aria-label={t("More in {group}", { group: title })}
                className="grid size-6 place-items-center rounded-md text-fg2 hover:bg-press hover:text-fg touch:size-9"
              >
                <Ellipsis size={14} aria-hidden />
              </button>
            }
          />
        )}
        {recovery}
        <Tip text={t("New sidebar folder")} side="right">
          <button
            type="button"
            aria-label={t("New sidebar folder")}
            onClick={org.create}
            className="grid size-6 place-items-center rounded-md text-mute hover:bg-hover hover:text-fg touch:size-9"
          >
            <FolderPlus size={15} aria-hidden />
          </button>
        </Tip>
      </header>
      <SidebarRows
        actions={{
          org,
          activeId,
          activeChat: match("/chat/:id", place.path)?.id,
          asleep,
          openingId,
          canStartChat,
          menuFor,
          onOpen: handleOpen,
          onNewChat: (agent) => navigate("/chat/new?with=" + encodeURIComponent(agent.id)),
        }}
        closed={closed}
      />
      {panels}
    </section>
  );
}
