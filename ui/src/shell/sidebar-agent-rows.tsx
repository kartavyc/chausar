import { ChevronRight, Ellipsis, Folder, FolderOpen, Plus } from "lucide-react";
import { useRef, useState } from "react";
import type { Agent } from "@/contracts";
import { agentName } from "@/features/agents/names";
import { Face } from "@/features/agents/use-agents";
import { t, tn } from "@/i18n";
import { ContextMenu, Dot, Menu, Spinner, Tip, cx, type MenuItem } from "@/kit";
import { compactAgents, type AgentFolderGroup } from "./agent-folders";

export const FOLDER_LIMIT = 6;

export function FolderGroup({
  group,
  closed,
  expanded,
  activeId,
  asleep,
  openingId,
  canStartChat,
  menuFor,
  onToggle,
  onToggleMore,
  onOpen,
  onNewChat,
}: {
  group: AgentFolderGroup;
  closed: boolean;
  expanded: boolean;
  activeId?: string;
  asleep: boolean;
  openingId: string | null;
  canStartChat: boolean;
  menuFor: (a: Agent) => MenuItem[];
  onToggle: () => void;
  onToggleMore: () => void;
  onOpen: (a: Agent) => void;
  onNewChat: (a: Agent) => void;
}) {
  const slice = expanded
    ? { shown: group.agents, hiddenCount: 0 }
    : compactAgents(group.agents, FOLDER_LIMIT, activeId);
  const Icon = closed ? Folder : FolderOpen;
  return (
    <div role="group" aria-label={group.folder}>
      <button
        type="button"
        aria-expanded={!closed}
        onClick={onToggle}
        className="flex h-7 w-full items-center gap-1.5 rounded-md px-1.5 text-left text-xs font-medium text-fg2 hover:bg-hover hover:text-fg touch:h-10 [@media(max-height:780px)_and_(pointer:fine)]:h-6"
      >
        <ChevronRight
          size={12}
          aria-hidden
          className={cx("shrink-0 text-mute transition-transform", !closed && "rotate-90")}
        />
        <Icon size={13} aria-hidden className="shrink-0 text-mute" />
        <span className="min-w-0 flex-1 truncate" dir="auto">
          {group.folder}
        </span>
        {closed && group.unread > 0 ? (
          <>
            <span
              aria-hidden
              className="nums rounded-full bg-accent-soft px-1.5 text-xs font-semibold text-accent-text"
            >
              {group.unread > 99 ? "99+" : group.unread}
            </span>
            <span className="sr-only">{", " + t("{n} unread", { n: group.unread })}</span>
          </>
        ) : closed && !asleep && group.working ? (
          <>
            <span aria-hidden className="size-2 shrink-0 rounded-full bg-accent" />
            <span className="sr-only">{", " + t("Working")}</span>
          </>
        ) : closed && !asleep && group.waiting ? (
          <>
            <Dot />
            <span className="sr-only">{", " + t("Needs you")}</span>
          </>
        ) : (
          <span aria-hidden className="nums text-xs text-mute">
            {group.agents.length}
          </span>
        )}
      </button>
      {!closed && (
        <ul className="ml-2.5 mt-0.5 flex flex-col gap-px border-l border-line pl-1.5">
          {slice.shown.map((agent) => (
            <AgentRow
              key={agent.id}
              agent={agent}
              active={activeId === agent.id}
              asleep={asleep}
              busy={openingId === agent.id}
              canStartChat={canStartChat}
              menu={menuFor(agent)}
              onOpen={() => onOpen(agent)}
              onNewChat={() => onNewChat(agent)}
            />
          ))}
          {(slice.hiddenCount > 0 || expanded) && group.agents.length > FOLDER_LIMIT && (
            <li>
              <button
                type="button"
                onClick={onToggleMore}
                className="flex h-7 w-full items-center rounded-md px-2 text-left text-xs font-medium text-mute hover:bg-hover hover:text-fg touch:h-10"
              >
                {expanded ? t("Show less") : t("Show {n} more", { n: slice.hiddenCount })}
              </button>
            </li>
          )}
        </ul>
      )}
    </div>
  );
}

export function AgentRow({
  agent,
  active,
  asleep,
  busy,
  canStartChat,
  menu,
  onOpen,
  onNewChat,
}: {
  agent: Agent;
  active: boolean;
  asleep: boolean;
  busy: boolean;
  canStartChat: boolean;
  menu: MenuItem[];
  onOpen: () => void;
  onNewChat: () => void;
}) {
  const [menuOpen, setMenuOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const name = agentName(agent);
  const paused = agent.state === "paused";
  const working = !asleep && agent.state === "active" && agent.activity === "working";
  const waiting = !asleep && agent.state === "active" && agent.activity === "waiting";
  const hasMenu = menu.some((item) => item && item !== "separator");

  return (
    <ContextMenu items={menu}>
      <li
        onKeyDown={(e) => {
          if ((e.key === "F10" && e.shiftKey) || e.key === "ContextMenu") {
            if (!hasMenu) return;
            e.preventDefault();
            e.stopPropagation();
            triggerRef.current?.focus();
            setMenuOpen(true);
          }
        }}
        className={cx(
          "group/agent relative flex h-[2.125rem] items-center gap-1 rounded-lg pl-2 pr-1 transition-colors touch:h-11 [@media(max-height:780px)_and_(pointer:fine)]:h-[1.75rem]",
          active
            ? "bg-surface font-semibold text-fg shadow-sm ring-1 ring-inset ring-line"
            : "text-fg2 hover:bg-hover hover:text-fg",
        )}
      >
        <button
          type="button"
          aria-busy={busy || undefined}
          onClick={onOpen}
          className="flex h-full min-w-0 flex-1 items-center gap-2 rounded-md text-left outline-none focus-visible:outline-2 focus-visible:outline-focus"
        >
          <span className={cx("relative shrink-0", paused && "opacity-55")}>
            <Face agent={agent} size={20} />
            {working && (
              <span
                aria-hidden
                className="absolute -bottom-0.5 -right-0.5 size-2 rounded-full bg-accent ring-1 ring-surface"
              />
            )}
          </span>
          <span className="min-w-0 flex-1 truncate" dir="auto">
            {name}
          </span>
          {paused && <span className="sr-only">{", " + t("Paused")}</span>}
          {!paused && working && <span className="sr-only">{", " + t("Working")}</span>}
          {!paused && waiting && <span className="sr-only">{", " + t("Needs you")}</span>}
        </button>
        {busy ? (
          <Spinner size={13} className="mr-1 shrink-0" />
        ) : agent.unread > 0 ? (
          <>
            <span
              aria-hidden
              className="nums mr-0.5 shrink-0 rounded-full bg-accent-soft px-1.5 text-xs font-semibold text-accent-text group-hover/agent:opacity-0 group-focus-within/agent:opacity-0 touch:opacity-100"
            >
              {agent.unread > 99 ? "99+" : agent.unread}
            </span>
            <span className="sr-only">{tn(agent.unread, "1 unread message", "{n} unread messages")}</span>
          </>
        ) : waiting ? (
          <Dot className="mr-1 shrink-0 group-hover/agent:opacity-0 group-focus-within/agent:opacity-0 touch:opacity-100" />
        ) : null}
        {(canStartChat || hasMenu) && (
          <div
            className={cx(
              "absolute right-1 top-1/2 flex -translate-y-1/2 items-center gap-0.5 rounded-md pl-1 transition-opacity touch:static touch:translate-y-0 touch:bg-transparent touch:pl-0 touch:opacity-100",
              active ? "bg-surface" : "bg-hover",
              menuOpen
                ? "opacity-100"
                : "opacity-0 group-hover/agent:opacity-100 group-focus-within/agent:opacity-100",
            )}
          >
            {canStartChat && (
              <Tip text={t("New chat")} side="top">
                <button
                  type="button"
                  aria-label={t("New chat with {name}", { name })}
                  onClick={onNewChat}
                  className="grid size-6 shrink-0 place-items-center rounded-md text-mute hover:bg-press hover:text-fg focus-visible:outline-2 focus-visible:outline-focus touch:size-9"
                >
                  <Plus size={14} strokeWidth={2} aria-hidden />
                </button>
              </Tip>
            )}
            {hasMenu && (
              <Menu
                open={menuOpen}
                onOpenChange={setMenuOpen}
                align="start"
                side="right"
                label={name}
                items={menu}
                trigger={
                  <button
                    ref={triggerRef}
                    type="button"
                    aria-label={t("More for {name}", { name })}
                    className="grid size-6 shrink-0 place-items-center rounded-md text-mute hover:bg-press hover:text-fg focus-visible:outline-2 focus-visible:outline-focus touch:size-9"
                  >
                    <Ellipsis size={14} aria-hidden />
                  </button>
                }
              />
            )}
          </div>
        )}
      </li>
    </ContextMenu>
  );
}
