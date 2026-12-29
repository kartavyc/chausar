import { isMemberChat } from "./member-memory";
import { JobLink, useJobActivity, type Activity } from "./job-activity";
import { desktopChat, historyDestination } from "./history-layout";
import { useChatMark } from "./mark-chat";
import { previews } from "@/kit/privacy";
import { historyPreview } from "@/features/chat/summary";
import { Archive, ArchiveRestore, ListFilter, Pin, PinOff, Plus, Search, Users, X } from "lucide-react";
import { DirectShortcut } from "./direct";
import { AgentFilterBar, buildAgentFilterItems } from "./agent-filter";
import { useCommands } from "@/shell/commands";
import {
  createContext,
  Fragment,
  useCallback,
  useContext,
  useDeferredValue,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { type Conversation, useAction, useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  ContextMenu,
  Empty,
  ErrorNote,
  IconButton,
  Load,
  Menu,
  StateIcon,
  Time,
  cx,
  useStore,
  type MenuItem,
} from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { groupAgentsByFolder } from "@/shell/agent-folders";
import { progress, progressLabel } from "./progress";
import { Link, go, usePlace } from "@/shell/router";
import { useHasTeamDraft } from "./team-post";
import { useDraftKeys, useHasDraft } from "./drafts";
import {
  clearChatAgentFilter,
  getChatAgentFilter,
  setChatAgentFilter,
  subscribeChatAgentFilter,
} from "./chat-filter";
import { agentName, cleanText } from "@/features/agents/names";
import { Face, useAgents, useWho } from "@/features/agents/use-agents";
import { useNeedsYou } from "@/features/home/use-needs-you";
import { useAgentAccess, useCan } from "@/shell/role";
import { useChatPages } from "./chat-pages";
import { ChatPageMore } from "./chat-page-more";
import { unreadGroupHeadings } from "./chat-order";
import { useOpenUnread } from "./open-unread";
import { ChatAlertButton } from "./chat-alert-control";

type Filter = "all" | "team" | "active" | "unread" | "archived";
// /chat and /chat/:id mount separate screens. Carry the explicit inline list
// selection across that single navigation, without changing links or saving searches.
let opening:
  | { server: string; workspace: string; path: string; filter: Filter; text: string; jump: string | null }
  | undefined;

function useListState() {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const { path, query } = usePlace();
  // Keep history open when the owner explicitly selected a row in it.
  const fromHistory =
    opening?.server === server.id && opening.workspace === workspace.id && opening.path === path
      ? opening
      : undefined;
  const requested = historyDestination(path, query.get("agent"), desktopChat(), query.get("history"));
  const [historyOpen, setHistoryOpen] = useState(requested || !!fromHistory);
  useLayoutEffect(() => {
    opening = undefined;
  }, [path]);
  const destination = requested ? (query.get("agent") ?? "") : undefined;
  const [previous, remember] = useState(destination);
  if (previous !== destination) {
    remember(destination);
    if (destination !== undefined) setHistoryOpen(true);
  }
  const queryAgent = query.get("agent")?.trim() || null;
  const [filter, setFilter] = useState<Filter>(fromHistory?.filter ?? "all");
  const [text, setText] = useState(fromHistory?.text ?? "");
  const storedAgent = useSyncExternalStore(
    subscribeChatAgentFilter,
    () => getChatAgentFilter(server.id, workspace.id),
    () => null,
  );
  const agentId = queryAgent ?? storedAgent;
  const jumpingRef = useRef<string | null>(fromHistory?.jump ?? null);
  const openRow = (id: string, keyboard: boolean) => {
    const jump = keyboard ? id : null;
    jumpingRef.current = jump;
    if (path === "/chat")
      opening = { server: server.id, workspace: workspace.id, path: `/chat/${id}`, filter, text, jump };
  };

  useEffect(() => {
    if (queryAgent) setChatAgentFilter(server.id, workspace.id, queryAgent);
  }, [queryAgent, server.id, workspace.id]);

  useEffect(() => {
    return () => {
      if (typeof window !== "undefined" && !window.location.pathname.startsWith("/chat")) {
        clearChatAgentFilter();
      }
    };
  }, []);

  const setAgentId = useCallback(
    (next: string | null) => {
      const normalized = next?.trim() || null;
      setChatAgentFilter(server.id, workspace.id, normalized);
      if (typeof window !== "undefined") {
        const params = new URLSearchParams(window.location.search);
        if (params.has("agent")) {
          if (normalized) params.set("agent", normalized);
          else params.delete("agent");
          const qs = params.toString();
          go(window.location.pathname + (qs ? `?${qs}` : ""), { replace: true });
        }
      }
    },
    [server.id, workspace.id],
  );

  return {
    filter,
    setFilter,
    text,
    setText,
    agentId,
    setAgentId,
    jumpingRef,
    openRow,
    historyOpen,
    setHistoryOpen,
  };
}
const ListState = createContext<ReturnType<typeof useListState> | null>(null);
// Keep the filter while changing chats, but forget searches on leaving this
// screen, changing workspace or changing server. The drawer uses the same list.
export function Chats({ children }: { children: ReactNode }) {
  const state = useListState();
  return <ListState.Provider value={state}>{children}</ListState.Provider>;
}
export function useListNavigation() {
  const state = useContext(ListState);
  if (!state) throw new Error("Conversation list needs a chat screen");
  return state;
}

/** Every conversation, the pinned ones first. Typing looks in titles and in what was said. */
export function ConversationList({
  current,
  onOpen,
  focusOnOpen,
}: {
  current?: string;
  onOpen?: () => void;
  focusOnOpen?: "current" | "search";
}) {
  const list = useRef<HTMLDivElement>(null);
  const requested = useRef(focusOnOpen);
  const waiting = useRef(false);
  const workspace = useWorkspace();
  const draftKey = useDraftKeys();
  const mark = useChatMark();
  const needs = useNeedsYou().conversations;
  const can = useCan();
  const hasAgents = useHas("agents.list");
  const canAgents = hasAgents && can("agents.list");
  const access = useAgentAccess();
  const { query: agentsQuery, byId: agentsById } = useAgents();
  const { byId, actor } = useWho();
  const asleep = useAsleep();
  const filters = {
    all: t("All conversations"),
    team: t("Team chats"),
    active: t("Unfinished work"),
    unread: t("Unread"),
    archived: t("Archived"),
  };
  const { filter, setFilter, text, setText, agentId, setAgentId, jumpingRef } = useListNavigation();
  const candidateAgent = canAgents && !agentsQuery.error && agentId ? agentsById.get(agentId) : undefined;
  const activeAgent =
    candidateAgent && candidateAgent.workspace_id === workspace.id && !candidateAgent.hidden
      ? candidateAgent
      : undefined;
  useEffect(() => {
    if (agentId && canAgents && agentsQuery.isSuccess && !activeAgent) {
      setAgentId(null);
    }
  }, [agentId, canAgents, agentsQuery.isSuccess, activeAgent, setAgentId]);

  const canStartChat =
    !!activeAgent && access([activeAgent.id], "chat") && can("conversations.create") && can("messages.send");
  const { ungrouped, folders } = groupAgentsByFolder(
    agentsQuery.isSuccess ? agentsQuery.data : [],
    workspace.id,
  );
  const visibleAgents = [...ungrouped, ...folders.flatMap((g) => g.agents)];
  const newKey = useCommands().find((c) => c.id === "chat.new")?.shortcut;
  const listInput = {
    ...(activeAgent ? { agent_id: activeAgent.id } : {}),
    ...(filter === "archived" ? { include_archived: true } : {}),
  };
  const { rows: fresh, query, pages, order } = useChatPages(listInput);
  // A failed next page does not invalidate earlier pages. A failed
  // refresh (including a change in access) must still hide the list.
  const pagingError =
    query === pages &&
    pages.isFetchNextPageError &&
    can("conversations.list") &&
    ["unavailable", "timeout", "rate_limited"].includes(pages.error.code);
  const rows = pagingError ? pages.data : fresh;
  const { rows: ordered, retainedId } = useOpenUnread(rows, {
    id: filter === "archived" || filter === "unread" ? undefined : current,
    scope: JSON.stringify([workspace.id, current, activeAgent?.id, filter, order]),
    order,
    workspace: workspace.id,
  });
  const activity = useJobActivity(filter === "archived" ? [] : (ordered ?? []), draftKey);
  const typed = useDeferredValue(text.trim());
  const search = typed.toLowerCase();
  const matches = (c: Conversation) => {
    if (c.workspace_id !== workspace.id || (typed && isMemberChat(c))) return false;
    if (activeAgent && !c.agent_ids.includes(activeAgent.id)) return false;
    if (filter === "archived") return c.state === "archived";
    if (filter === "team") return c.kind === "group";
    const work = activity.get(c.id);
    if (filter === "active")
      return c.active.length > 0 || c.queued > 0 || !!work?.active || !!work?.attention;
    if (filter === "unread") return c.unread > 0 || !!work?.fresh;
    return true;
  };
  const selected = (ordered ?? []).filter(matches);
  const visible = selected.filter(
    (c) =>
      !typed ||
      c.title.toLowerCase().includes(search) ||
      c.agent_ids.some((id) => byId.get(id)?.name.toLowerCase().includes(search)),
  );
  const { firstUnread, afterUnread } = unreadGroupHeadings(
    order === "unread_group" ? visible : [],
    retainedId,
  );

  // A cached conversation can load before the page knows the list fits.
  // Only consume the keyboard jump once its row mounts. Leave a search or
  // another control alone if the person moved focus while the list loaded.
  useLayoutEffect(() => {
    if (!current || jumpingRef.current !== current || query.isPending) return;
    jumpingRef.current = null;
    const row = list.current?.querySelector<HTMLElement>('[data-chat-link][aria-current="page"]');
    const active = document.activeElement;
    if (
      active !== document.body &&
      active !== row &&
      !active?.matches("#main [data-chat-main] textarea[data-message]")
    )
      return;
    if (!row?.getClientRects().length) return;
    row.focus({ preventScroll: true });
    row.scrollIntoView({ block: "nearest" });
  }, [current, jumpingRef, query.isPending]);

  useLayoutEffect(() => {
    const root = list.current;
    if (!root || !requested.current) return;
    const search = root.querySelector("input");
    if (requested.current === "current" && query.isPending) {
      waiting.current = true;
      search?.focus();
      return;
    }
    const row =
      requested.current === "current" &&
      (root.querySelector<HTMLElement>('[data-chat-link][aria-current="page"]') ??
        root.querySelector<HTMLElement>("[data-chat-link]"));
    requested.current = undefined;
    if (!waiting.current || document.activeElement === search) (row || search)?.focus();
  }, [query.isPending]);

  const agentItems = buildAgentFilterItems({
    ungrouped,
    folders,
    activeId: activeAgent?.id,
    onSelect: setAgentId,
  });

  const filterMenuItems: MenuItem[] = [
    ...(Object.keys(filters) as (keyof typeof filters)[]).map((key) => ({
      label: filters[key],
      checked: key === filter,
      onSelect: () => setFilter(key),
    })),
    ...(canAgents && visibleAgents.length > 0
      ? (["separator", { heading: t("Agent") }, ...agentItems] as MenuItem[])
      : []),
  ];

  const startWithAgent = () => {
    if (!activeAgent) return;
    go(`/chat/new?with=${encodeURIComponent(activeAgent.id)}`);
    onOpen?.();
  };

  return (
    <div ref={list} className="flex min-h-0 flex-1 flex-col h-full">
      <div className="flex items-center gap-1 px-2.5 py-2">
        <label className="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-lg bg-wash px-2.5 text-mute focus-within:outline-2 focus-within:outline-focus touch:h-10">
          <Search size={15} aria-hidden className="shrink-0" />
          <input
            value={text}
            onChange={(e) => {
              requested.current = undefined;
              setText(e.target.value);
            }}
            placeholder={t("Search chats")}
            aria-label={t("Search conversations")}
            className="min-w-0 flex-1 bg-transparent text-fg outline-none"
          />
          {text && (
            <button type="button" aria-label={t("Clear search")} onClick={() => setText("")}>
              <X size={14} aria-hidden />
            </button>
          )}
        </label>
        <Menu
          trigger={<IconButton icon={ListFilter} label={t("Filter conversations")} plainTip />}
          items={filterMenuItems}
        />
        {can("conversations.create") && (
          <IconButton
            icon={Plus}
            label={t("New conversation")}
            shortcut={newKey}
            onClick={() => {
              go("/chat/new");
              onOpen?.();
            }}
          />
        )}
      </div>
      <AgentFilterBar
        activeAgent={activeAgent}
        showTrigger={canAgents && visibleAgents.length > 1}
        canStartChat={canStartChat}
        items={agentItems}
        onStartChat={startWithAgent}
        onClear={() => setAgentId(null)}
      />
      {filter === "all" && !text && !activeAgent && <DirectShortcut onOpen={onOpen} />}
      {filter !== "all" && (
        <button
          type="button"
          aria-label={t("Clear conversation filter")}
          onClick={() => setFilter("all")}
          className="mx-2 mb-1 flex items-center justify-between rounded-md bg-accent-soft px-2.5 py-1.5 text-sm text-accent-text"
        >
          {filters[filter]}
          <X size={14} aria-hidden />
        </button>
      )}
      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-3">
        {query.error && !pagingError ? (
          <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
        ) : (
          <Load
            query={query}
            rows={6}
            empty={
              activeAgent ? (
                <Empty
                  className="px-3 py-10"
                  title={t("No conversations with {name}", { name: agentName(activeAgent) })}
                  action={
                    canStartChat && activeAgent.state !== "archived" ? (
                      <Button size="sm" onClick={startWithAgent}>
                        {t("New chat with {name}", { name: agentName(activeAgent) })}
                      </Button>
                    ) : undefined
                  }
                />
              ) : (
                <Empty className="px-3 py-10" title={t("Conversations appear here")} />
              )
            }
          >
            {() => (
              <>
                <ul className="flex flex-col gap-0.5">
                  {visible.map((c, index) => (
                    <Fragment key={c.id}>
                      {(index === firstUnread || index === afterUnread) && (
                        <li role="presentation" className="px-2 pb-1 pt-2 text-sm font-medium text-fg2">
                          <h3>{index === firstUnread ? t("Unread") : t("Other chats")}</h3>
                        </li>
                      )}
                      <Item
                        c={c}
                        work={activity.get(c.id)}
                        actor={actor}
                        mark={c.id === current ? undefined : mark(c)}
                        draftKey={draftKey(c.id)}
                        asleep={asleep}
                        needs={needs.has(c.id)}
                        on={c.id === current}
                        onOpen={onOpen}
                      />
                    </Fragment>
                  ))}
                </ul>
                {!visible.length && !pages.hasNextPage && (
                  <div className="px-2 py-3 text-sm text-mute">
                    <p>
                      {activeAgent
                        ? t("No conversations with {name}", { name: agentName(activeAgent) })
                        : t("No matching conversations")}
                    </p>
                    {activeAgent && canStartChat && activeAgent.state !== "archived" && (
                      <Button size="sm" className="mt-2" onClick={startWithAgent}>
                        {t("New chat with {name}", { name: agentName(activeAgent) })}
                      </Button>
                    )}
                  </div>
                )}
                <ChatPageMore pages={pages} />
                {typed.length > 1 && (
                  <Said
                    text={typed}
                    matches={
                      filter === "all" && !activeAgent ? undefined : new Set(selected.map((c) => c.id))
                    }
                    onOpen={onOpen}
                  />
                )}
              </>
            )}
          </Load>
        )}
      </div>
    </div>
  );
}

type ItemProps = {
  work?: Activity;
  mark: ReturnType<ReturnType<typeof useChatMark>>;
  actor: ReturnType<typeof useWho>["actor"];
  draftKey: string;
  c: Conversation;
  asleep: boolean;
  needs: boolean;
  on: boolean;
  onOpen?: () => void;
};
function Item({ c, work, mark, actor, asleep, needs, on, onOpen, draftKey }: ItemProps) {
  const { openRow } = useListNavigation();
  const draft = useHasDraft(draftKey);
  const teamDraft = useHasTeamDraft(draftKey, c);
  const excerpts = useStore(previews, (p) => p.excerpts);
  const { byId } = useAgents();
  const update = useAction("conversations.update");
  const archive = useAction("conversations.archive");
  const restore = useAction("conversations.restore");
  const can = useCan();
  const { state } = progress(c, asleep, byId);
  const label = progressLabel(state);
  const preview = excerpts ? historyPreview(c.preview, c.preview_sender?.kind === "agent") : "";
  const compact = !!(
    (needs && !asleep) ||
    label ||
    (preview && (c.unread || (!work?.fresh && !work?.attention)))
  );
  // The first agent is the default responder, not necessarily the writer.
  // A system line (including imports) or an older server has no human attribution.
  const first = byId.get(c.agent_ids[0] ?? "");
  const sender = c.preview_sender;
  const who =
    excerpts &&
    c.preview &&
    sender &&
    sender.kind !== "chausar" &&
    !(sender.kind === "agent" && byId.get(sender.agent_id)?.lead && c.kind !== "group")
      ? actor(sender)
      : null;
  return (
    <ContextMenu
      items={[
        mark,
        can("conversations.update") && {
          label: c.pinned ? t("Unpin") : t("Pin"),
          icon: c.pinned ? PinOff : Pin,
          onSelect: () => update.mutate({ id: c.id, pinned: !c.pinned }),
        },
        c.state === "archived"
          ? can("conversations.restore") && {
              label: t("Open it again"),
              icon: ArchiveRestore,
              onSelect: () => restore.mutate({ id: c.id }),
            }
          : can("conversations.archive") && {
              label: c.active.length ? t("Archive and stop current replies") : t("Archive"),
              icon: Archive,
              onSelect: () => archive.mutate({ id: c.id }),
            },
      ]}
    >
      <li
        className={cx(
          "group/chat-row relative flex items-center gap-2.5 rounded-xl px-2.5 py-2.5 transition-colors",
          on ? "bg-surface shadow-xs ring-1 ring-inset ring-line" : "hover:bg-hover",
        )}
      >
        {c.kind === "group" ? (
          <span
            title={t("Team chat")}
            className="grid size-8 shrink-0 place-items-center rounded-lg bg-mkt-tint text-mkt"
          >
            <Users aria-hidden size={17} />
          </span>
        ) : (
          <Face agent={first} size={32} />
        )}
        <div className="min-w-0 flex-1">
          <p className="flex items-baseline gap-2">
            <Link
              to={`/chat/${c.id}`}
              data-chat-link=""
              title={cleanText(c.title) || t("New conversation")}
              onClick={(e) => {
                if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
                if (!on && !onOpen && e.currentTarget.closest("aside")) openRow(c.id, e.detail === 0);
                onOpen?.();
              }}
              aria-current={on ? "page" : undefined}
              className={cx(
                "min-w-0 flex-1 line-clamp-2 wrap-anywhere outline-none after:absolute after:inset-0 after:rounded-md focus-visible:after:outline-2 focus-visible:after:outline-focus",
                c.unread > 0 || on ? "font-semibold" : "font-medium",
              )}
            >
              {cleanText(c.title) || t("New conversation")}
            </Link>
            {(draft || teamDraft) && (
              <span className="shrink-0 text-xs font-medium text-accent-text">
                {teamDraft ? (draft ? t("2 drafts") : t("Team draft")) : t("Draft")}
              </span>
            )}
            {c.pinned && (
              <Pin size={12} aria-label={t("Pinned")} className="shrink-0 self-center text-mute" />
            )}
          </p>
          <p className="flex items-center gap-1.5 text-sm text-mute">
            {needs && !asleep ? (
              <>
                <StateIcon tone="needs" size={13} />
                <span className={cx("truncate", on ? "text-fg" : "text-wait-strong")}>{t("Needs you")}</span>
              </>
            ) : label ? (
              <span
                className={cx(
                  "truncate",
                  on ? "text-fg" : (state === "working" || state === "checking") && "text-accent-text",
                )}
              >
                {label}
              </span>
            ) : excerpts && (!work || compact) ? (
              <span className={cx("truncate", c.unread > 0 && "text-fg2")}>
                {who && (
                  <>
                    <bdi>{who}</bdi>
                    {": "}
                  </>
                )}
                {preview || t("Empty")}
              </span>
            ) : null}
            {work && <JobLink activity={work} chat={c} compact={compact} current={on} onOpen={onOpen} />}
            {c.unread > 0 && !on ? (
              <>
                <span className="sr-only">{t("{n} unread", { n: c.unread })}</span>
                <span
                  aria-hidden
                  className="ml-auto rounded-full bg-accent-soft px-1.5 text-xs font-semibold text-accent-text"
                >
                  {c.unread}
                </span>
              </>
            ) : (
              <Time at={c.last_at} className="ml-auto shrink-0 pl-1 text-xs" />
            )}
          </p>
        </div>
        <div
          className={cx(
            "relative z-10 empty:hidden",
            c.alerts_paused_until == null &&
              "opacity-0 transition-opacity group-hover/chat-row:opacity-100 group-focus-within/chat-row:opacity-100 touch:opacity-100",
          )}
        >
          <ChatAlertButton chat={c} />
        </div>
      </li>
    </ContextMenu>
  );
}

/** What was said, with the words that matched marked. */
function Said({ text, matches, onOpen }: { text: string; matches?: Set<string>; onOpen?: () => void }) {
  const excerpts = useStore(previews, (p) => p.excerpts);
  const allowed = useCan()("messages.search");
  const hits = useOp("messages.search", { query: text, limit: 20 }, { enabled: allowed });
  if (!allowed) return null;
  if (hits.error) return <ErrorNote error={hits.error} onRetry={() => void hits.refetch()} />;
  const visible = hits.data?.filter((h) => !matches || matches.has(h.conversation_id));
  if (!visible?.length) return null;
  return (
    <section aria-label={t("In messages")} className="mt-3">
      <h3 className="px-2 pb-1 text-sm text-mute">{t("In messages")}</h3>
      <ul className="flex flex-col gap-0.5">
        {visible.map((h) => (
          <li key={h.message_id} className="relative rounded-md px-2 py-1.5 hover:bg-hover">
            <Link
              to={`/chat/${h.conversation_id}?message=${h.message_id}`}
              onClick={onOpen}
              className="line-clamp-2 wrap-anywhere font-medium after:absolute after:inset-0"
            >
              {cleanText(h.conversation_title) || t("New conversation")}
            </Link>
            {excerpts && (
              <p className="line-clamp-2 text-sm text-fg2">
                <Marked text={h.snippet} />
              </p>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
/** The engine marks matches with square brackets. */
export const Marked = ({ text }: { text: string }) =>
  text.split(/\[([^\]]*)\]/).map((s, i) =>
    i % 2 ? (
      <mark key={i} className="bg-transparent font-semibold text-fg">
        {s}
      </mark>
    ) : (
      s
    ),
  );
