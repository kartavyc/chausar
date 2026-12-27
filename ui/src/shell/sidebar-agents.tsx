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
  useRef,
  useState,
} from "react";
import type { Agent } from "@/contracts";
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
import { agentName } from "@/features/agents/names";
import { Face, useAgents } from "@/features/agents/use-agents";
import { getChatAgentFilter, subscribeChatAgentFilter } from "@/features/chat/chat-filter";
import { useDirectDrafts } from "@/features/chat/direct-drafts";
import { useAgentActions } from "@/features/agents/actions";
import { t } from "@/i18n";
import { ContextMenu, Dot, Menu, Tip, cx, toastError, type MenuItem } from "@/kit";
import { compactAgents, agentConversations } from "./agent-folders";
import { pickAgentChat } from "./agent-attention";
import { useAsleep } from "./asleep";
import { ui } from "./layout";
import { useCan, useOwner } from "./role";
import { go, match, usePlace } from "./router";
import { SidebarRows } from "./sidebar-agent-rows";
import { useSidebarFolders } from "./sidebar-folders";
import type { Entry, SidebarTree } from "./sidebar-tree";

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
  const me = useOp("people.me", {}, { topics: ["devices"] });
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
    <WorkspaceAgents key={scope} rail={rail} scope={scope} serverId={server.id} workspaceId={workspace.id} />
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
  trigger,
}: {
  tree: SidebarTree;
  onPick: (entry: Entry) => void;
  trigger: ReactNode;
}) {
  const items: MenuItem[] = [];
  function add(rows: Entry[], heading: string) {
    if (!rows.length) return;
    if (items.length) items.push("separator");
    items.push({ heading });
    for (const row of rows)
      items.push({
        label: row.label,
        hint: row.unread > 0 ? t("{n} unread", { n: row.unread }) : undefined,
        onSelect: () => onPick(row),
      });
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
}: {
  rail: boolean;
  scope: string;
  serverId: string;
  workspaceId: string;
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

  const controls = useAgentActions();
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
  const list = opQuery(engine, workspaceId, "conversations.list", { limit: 1000 });
  const chats = useQuery({
    ...list,
    queryKey: [...list.queryKey, "sidebar", scope],
    enabled: channels,
    gcTime: 0,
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
  const org = useSidebarFolders(
    scope,
    workspaceId,
    query.error ? [] : (query.data ?? []),
    channels && !chats.error ? (chats.data ?? []) : [],
    direct && !directory.error && directory.isFetchedAfterMount ? directory.data : undefined,
  );
  const { tree } = org;
  const title = tree.entries.some((e) => e.kind !== "agents") ? t("Your team") : t("Your agents");
  const closed = org.closed("all") && !rail;
  const returnTo = useRef<HTMLButtonElement>(null);
  const [openingId, setOpeningId] = useState<string | null>(null);
  const controllerRef = useRef<AbortController | null>(null);
  // Changing the main chat or its visible panel cancels a pending selection.
  useLayoutEffect(() => () => controllerRef.current?.abort(), [place]);

  const visible = [...tree.rows("top"), ...tree.below("")].flatMap((e) =>
    e.kind === "agents" ? [e.agent] : [],
  );
  if (!tree.entries.length && !tree.folders.length) return null;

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

  const menuFor = (agent: Agent, ref: RefObject<HTMLElement | null> = returnTo): MenuItem[] => [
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
  ];
  const panels = (
    <>
      {controls.panels}
      {publishing && canShare && visible.some((a) => a.id === publishing) && (
        <Suspense>
          <SubmissionDialog agent={publishing} close={() => publish(undefined)} />
        </Suspense>
      )}
    </>
  );
  if (rail) {
    const railAgents = compactAgents(visible, RAIL_LIMIT, activeId).shown.slice(0, RAIL_LIMIT);
    const hasMore = tree.entries.length > railAgents.length;
    return (
      <section aria-label={title} className="mt-4 [@media(max-height:780px)]:mt-1">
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
                tree={tree}
                onPick={handleOpen}
                trigger={
                  <button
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
            trigger={
              <button
                type="button"
                aria-label={t("More in {group}", { group: title })}
                className="grid size-6 place-items-center rounded-md text-fg2 hover:bg-press hover:text-fg touch:size-9"
              >
                <Ellipsis size={14} aria-hidden />
              </button>
            }
          />
        )}
        <Tip text={t("New sidebar folder")} side="right">
          <button
            type="button"
            ref={returnTo}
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
      {org.dialog}
      {panels}
    </section>
  );
}
