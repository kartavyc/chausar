import {
  BellOff,
  ChevronRight,
  Ellipsis,
  Folder,
  FolderOpen,
  Hash,
  Pin,
  Plus,
  UserRound,
} from "lucide-react";
import { useId, useRef, useState, type RefObject } from "react";
import type { Agent } from "@/contracts";
import { agentNoticesMuted } from "@/features/agents/member-notice-access";
import { Face } from "@/features/agents/use-agents";
import { t, tn } from "@/i18n";
import { ContextMenu, Dot, Menu, Spinner, Tip, cx, type MenuItem } from "@/kit";
import type { Organization } from "./sidebar-folders";
import type { AgentEntry, Entry, Folder as Group } from "./sidebar-tree";

type Actions = {
  org: Organization;
  activeId?: string;
  activeChat?: string;
  asleep: boolean;
  openingId: string | null;
  canStartChat: (agent: Agent) => boolean;
  menuFor: (entry: AgentEntry, ref: RefObject<HTMLElement | null>) => MenuItem[];
  onOpen: (e: Entry) => void;
  onNewChat: (a: Agent) => void;
};

const moreLook =
  "grid size-6 shrink-0 place-items-center rounded-md text-mute hover:bg-press hover:text-fg focus-visible:outline-2 focus-visible:outline-focus touch:size-9";
const heading =
  "flex h-7 min-w-0 flex-1 items-center gap-1.5 rounded-md px-1.5 text-left text-xs font-medium text-fg2 hover:bg-hover hover:text-fg touch:h-10 [@media(max-height:780px)_and_(pointer:fine)]:h-6";
const active = (a: Actions, e: Entry) =>
  e.kind === "agents" ? a.activeId === e.agent.id : e.kind === "channels" && a.activeChat === e.chat;
function useRowMenu() {
  const description = useId();
  const [open, set] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  return {
    description,
    open,
    ref,
    key(e: React.KeyboardEvent) {
      if ((e.key === "F10" && e.shiftKey) || e.key === "ContextMenu") {
        e.preventDefault();
        e.stopPropagation();
        ref.current?.focus();
        set(true);
      }
    },
    button: (name: string, items: MenuItem[], label?: string) => (
      <Menu
        open={open}
        onOpenChange={set}
        align="start"
        side="right"
        label={name}
        items={items}
        trigger={
          <button
            ref={ref}
            type="button"
            aria-label={label ?? t("More for {name}", { name })}
            aria-describedby={label ? description : undefined}
            className={moreLook}
          >
            <Ellipsis size={14} aria-hidden />
          </button>
        }
      />
    ),
  };
}

function FolderGroup({ folder, siblings, actions }: { folder: Group; siblings: Group[]; actions: Actions }) {
  const { org, asleep } = actions;
  const { id, label } = folder;
  const closed = org.closed(id);
  const all = org.tree.below(id);
  const unread = all.reduce((n, e) => n + e.unread, 0);
  const has = (state: string) =>
    !asleep &&
    all.some((e) => e.kind === "agents" && e.agent.state === "active" && e.agent.activity === state);
  const Icon = closed ? Folder : FolderOpen;
  const menu = useRowMenu();
  const items = org.folderMenu(folder, siblings);
  return (
    <div role="group" aria-label={label}>
      <ContextMenu items={items}>
        <div {...org.drag(id, siblings, true)} className="group/folder flex items-center rounded-md">
          <button
            data-sidebar-row={id}
            onKeyDown={menu.key}
            type="button"
            aria-expanded={!closed}
            onClick={() => org.toggle(id)}
            className={heading}
            title={label}
          >
            <ChevronRight
              size={12}
              aria-hidden
              className={cx("shrink-0 text-mute transition-transform", !closed && "rotate-90")}
            />
            <Icon size={13} aria-hidden className="shrink-0 text-mute" />
            <bdi className="min-w-0 flex-1 truncate">{label}</bdi>
            {closed && unread > 0 ? (
              <>
                <span
                  aria-hidden
                  className="nums rounded-full bg-accent-soft px-1.5 text-xs font-semibold text-accent-text"
                >
                  {unread > 99 ? "99+" : unread}
                </span>
                <span className="sr-only">{", " + t("{n} unread", { n: unread })}</span>
              </>
            ) : closed && has("working") ? (
              <>
                <span aria-hidden className="size-2 shrink-0 rounded-full bg-accent" />
                <span className="sr-only">{", " + t("Working")}</span>
              </>
            ) : closed && has("waiting") ? (
              <>
                <Dot />
                <span className="sr-only">{", " + t("Needs you")}</span>
              </>
            ) : (
              <span aria-hidden className="nums text-xs text-mute">
                {all.length}
              </span>
            )}
          </button>
          <div
            className={cx(
              !menu.open &&
                "opacity-0 group-hover/folder:opacity-100 group-focus-within/folder:opacity-100 touch:opacity-100",
            )}
          >
            {menu.button(label, items)}
          </div>
        </div>
      </ContextMenu>
      {!closed && (
        <div className="ml-1.5 mt-0.5 flex flex-col gap-px border-l border-line pl-1">
          <Rows actions={actions} entries={org.tree.rows(id)} />
          <Folders actions={actions} parent={id} />
        </div>
      )}
    </div>
  );
}

function Folders({ actions, parent }: { actions: Actions; parent: string }) {
  const siblings = actions.org.tree.children(parent);
  return siblings.map((folder) => (
    <FolderGroup key={folder.id} folder={folder} siblings={siblings} actions={actions} />
  ));
}

function SectionHeading({ section, org }: { section: Group; org: Organization }) {
  const menu = useRowMenu();
  const { id, label } = section;
  const items = org.arrange(section, org.tree.sections);
  const movable = items.some(Boolean);
  return (
    <ContextMenu items={items}>
      <div className="group/section flex items-center" {...(movable ? org.drag(id, org.tree.sections) : {})}>
        <button
          type="button"
          className={heading}
          aria-expanded={!org.closed(id)}
          onClick={() => org.toggle(id)}
          onKeyDown={movable ? menu.key : undefined}
        >
          <ChevronRight size={12} aria-hidden className={cx(!org.closed(id) && "rotate-90")} />
          {label}
        </button>
        {movable && (
          <div
            className={cx(
              !menu.open &&
                "opacity-0 group-hover/section:opacity-100 group-focus-within/section:opacity-100 touch:opacity-100",
            )}
          >
            {menu.button(label, items)}
          </div>
        )}
      </div>
    </ContextMenu>
  );
}

export function SidebarRows({ actions, closed }: { actions: Actions; closed: boolean }) {
  const { org } = actions;
  const top = org.tree.rows("top");
  const { sections } = org.tree;
  const pinned = <Rows actions={actions} entries={top} />;
  if (closed) {
    const selected = org.tree.entries.filter((e) => active(actions, e) && !top.includes(e));
    return (
      <>
        {pinned}
        <Rows actions={actions} entries={selected} />
      </>
    );
  }
  const grouped = org.tree.folders.length > 0;
  return (
    <div className="flex flex-col gap-1">
      {!!top.length && (
        <div role="group" aria-label={t("Pinned")}>
          {pinned}
        </div>
      )}
      <div role="group" aria-label={t("Unassigned")}>
        {grouped && (
          <div className="flex" {...org.drag("", [], true)}>
            <button
              type="button"
              className={heading}
              aria-expanded={!org.closed("unassigned")}
              onClick={() => org.toggle("unassigned")}
            >
              <ChevronRight size={12} aria-hidden className={cx(!org.closed("unassigned") && "rotate-90")} />
              {t("Unassigned")}
            </button>
          </div>
        )}
        {(!grouped || !org.closed("unassigned")) &&
          sections.map((s) => (
            <div key={s.id} role="group" aria-label={s.label}>
              {(s.id !== "agents" || sections.length > 1) && <SectionHeading org={org} section={s} />}
              {(!org.closed(s.id) || (s.id === "agents" && sections.length === 1)) && (
                <Rows actions={actions} entries={s.rows} />
              )}
            </div>
          ))}
      </div>
      <Folders actions={actions} parent="" />
    </div>
  );
}

function Rows({ actions, entries }: { actions: Actions; entries: Entry[] }) {
  const [expanded, set] = useState(false);
  const shown = expanded
    ? entries
    : entries.filter(
        (e, i) =>
          i < 6 ||
          e.pinned ||
          actions.org.tree.pin(e.id) ||
          e.unread > 0 ||
          active(actions, e) ||
          (e.kind === "agents" && (e.agent.activity === "working" || e.agent.activity === "waiting")),
      );
  if (!entries.length) return null;
  return (
    <ul className="flex flex-col gap-px">
      {shown.map((entry) => (
        <SidebarRow key={entry.id} entry={entry} siblings={entries} actions={actions} />
      ))}
      {(shown.length < entries.length || (expanded && entries.length > 6)) && (
        <li>
          <button
            type="button"
            onClick={() => set(!expanded)}
            className="flex h-7 w-full items-center rounded-md px-2 text-left text-xs font-medium text-mute hover:bg-hover hover:text-fg touch:h-10"
          >
            {expanded ? t("Show less") : t("Show {n} more", { n: entries.length - shown.length })}
          </button>
        </li>
      )}
    </ul>
  );
}

function SidebarRow({ actions, entry, siblings }: { actions: Actions; entry: Entry; siblings: Entry[] }) {
  const row = useRowMenu();
  const { org, asleep, onOpen, onNewChat } = actions;
  const name = entry.label;
  const agent = entry.kind === "agents" ? entry.agent : undefined;
  const selected = active(actions, entry);
  const busy = actions.openingId === agent?.id;
  const paused = agent?.state === "paused";
  const working = !asleep && agent?.state === "active" && agent.activity === "working";
  const waiting = !asleep && agent?.state === "active" && agent.activity === "waiting";
  const menu = entry.kind === "agents" ? actions.menuFor(entry, row.ref) : org.entryMenu(entry, siblings);
  const openLook =
    "flex h-full min-w-0 flex-1 items-center gap-2 rounded-md text-left outline-none focus-visible:outline-2 focus-visible:outline-focus";
  const pinStatus = useId();
  const muteStatus = useId();
  const pinned = org.tree.pin(entry.id);
  const muted = agentNoticesMuted(agent);
  const badge = pinned && <Pin size={12} className="shrink-0 text-mute" aria-hidden />;
  return (
    <ContextMenu items={menu}>
      <li
        {...org.drag(entry.id, siblings)}
        onKeyDown={row.key}
        className={cx(
          "group/agent relative flex h-[2.125rem] items-center gap-1 rounded-lg pl-2 pr-1 transition-colors touch:h-11 [@media(max-height:780px)_and_(pointer:fine)]:h-[1.75rem]",
          selected
            ? "bg-surface font-semibold text-fg shadow-sm ring-1 ring-inset ring-line"
            : "text-fg2 hover:bg-hover hover:text-fg",
        )}
      >
        {agent ? (
          <button
            type="button"
            aria-current={selected || undefined}
            aria-busy={busy || undefined}
            aria-describedby={
              [pinned && pinStatus, muted && muteStatus].filter(Boolean).join(" ") || undefined
            }
            onClick={() => onOpen(entry)}
            data-sidebar-row={entry.id}
            className={openLook}
            title={name}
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
            <bdi className="min-w-0 flex-1 truncate">{name}</bdi>
            {muted && <BellOff size={12} className="shrink-0 text-mute" aria-hidden />}
            {badge}
            {paused && <span className="sr-only">{", " + t("Paused")}</span>}
            {working && <span className="sr-only">{", " + t("Working")}</span>}
            {waiting && <span className="sr-only">{", " + t("Needs you")}</span>}
          </button>
        ) : entry.kind === "people" ? (
          <a
            href="/chat/people"
            draggable={false}
            aria-describedby={pinned ? pinStatus : undefined}
            data-sidebar-row={entry.id}
            className={openLook}
            title={name}
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
              e.preventDefault();
              onOpen(entry);
            }}
          >
            <UserRound size={16} aria-hidden className="shrink-0 text-mute" />
            <bdi id={row.description} className="min-w-0 flex-1 truncate">
              {name}
            </bdi>
            {badge}
          </a>
        ) : (
          <button
            type="button"
            aria-describedby={pinned ? pinStatus : undefined}
            data-sidebar-row={entry.id}
            className={openLook}
            title={name}
            onClick={() => onOpen(entry)}
            aria-current={selected || undefined}
          >
            <Hash size={16} aria-hidden className="shrink-0 text-mute" />
            <bdi className="min-w-0 flex-1 truncate">{name}</bdi>
            {badge}
          </button>
        )}
        {pinned && (
          <span id={pinStatus} className="sr-only">
            {t("Pinned")}
          </span>
        )}
        {muted && (
          <span id={muteStatus} className="sr-only">
            {t("Agent notifications muted")}
          </span>
        )}
        {busy ? (
          <Spinner size={13} className="mr-1 shrink-0" />
        ) : entry.unread > 0 ? (
          <>
            <span
              aria-hidden
              className="nums mr-0.5 shrink-0 rounded-full bg-accent-soft px-1.5 text-xs font-semibold text-accent-text group-hover/agent:opacity-0 group-focus-within/agent:opacity-0 touch:opacity-100"
            >
              {entry.unread > 99 ? "99+" : entry.unread}
            </span>
            <span className="sr-only">{tn(entry.unread, "1 unread message", "{n} unread messages")}</span>
          </>
        ) : waiting ? (
          <Dot className="mr-1 shrink-0 group-hover/agent:opacity-0 group-focus-within/agent:opacity-0 touch:opacity-100" />
        ) : null}
        <div
          className={cx(
            "absolute right-1 top-1/2 flex -translate-y-1/2 items-center gap-0.5 rounded-md pl-1 transition-opacity touch:static touch:translate-y-0 touch:bg-transparent touch:pl-0 touch:opacity-100",
            selected ? "bg-surface" : "bg-hover",
            !row.open && "opacity-0 group-hover/agent:opacity-100 group-focus-within/agent:opacity-100",
          )}
        >
          {agent && actions.canStartChat(agent) && (
            <Tip text={t("New chat")} side="top">
              <button
                type="button"
                aria-label={t("New chat with {name}", { name })}
                onClick={() => onNewChat(agent)}
                className={moreLook}
              >
                <Plus size={14} strokeWidth={2} aria-hidden />
              </button>
            </Tip>
          )}
          {row.button(name, menu, entry.kind === "people" ? t("Person options") : undefined)}
        </div>
      </li>
    </ContextMenu>
  );
}

export function RailAgentRow({
  entry,
  active,
  busy,
  asleep,
  onOpen,
  menuFor,
}: {
  entry: AgentEntry;
  active: boolean;
  busy: boolean;
  asleep: boolean;
  onOpen: () => void;
  menuFor: Actions["menuFor"];
}) {
  const row = useRowMenu();
  const { agent, label, unread } = entry;
  const items = menuFor(entry, row.ref);
  const muteStatus = useId();
  const muted = agentNoticesMuted(agent);
  const working = !asleep && agent.state === "active" && agent.activity === "working";
  const waiting = !asleep && agent.state === "active" && agent.activity === "waiting";
  return (
    <ContextMenu items={items}>
      <li className="group/rail relative" onKeyDown={row.key}>
        <Tip text={muted ? t("{name} · Notifications muted", { name: label }) : label} side="right">
          <button
            type="button"
            aria-label={label}
            aria-describedby={
              [unread > 0 && row.description, muted && muteStatus].filter(Boolean).join(" ") || undefined
            }
            aria-current={active || undefined}
            aria-busy={busy || undefined}
            onClick={onOpen}
            data-sidebar-row={entry.id}
            className={cx(
              "relative flex h-[2.125rem] w-full items-center justify-center rounded-lg pr-2 transition-colors touch:h-11 [@media(max-height:780px)_and_(pointer:fine)]:h-[1.75rem]",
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
            {muted && <BellOff size={11} className="absolute bottom-0.5 left-0.5 text-mute" aria-hidden />}
            {(unread > 0 || waiting) && <Dot className="absolute right-0.5 top-0.5" />}
          </button>
        </Tip>
        {unread > 0 && (
          <span id={row.description} className="sr-only">
            {tn(unread, "1 unread message", "{n} unread messages")}
          </span>
        )}
        {muted && (
          <span id={muteStatus} className="sr-only">
            {t("Agent notifications muted")}
          </span>
        )}
        <div
          className={cx(
            "absolute -right-1 bottom-0 rounded-md bg-surface touch:bg-transparent",
            !row.open &&
              "opacity-0 group-hover/rail:opacity-100 group-focus-within/rail:opacity-100 touch:opacity-100",
          )}
        >
          {row.button(label, items)}
        </div>
      </li>
    </ContextMenu>
  );
}
