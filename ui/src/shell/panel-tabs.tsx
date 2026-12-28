import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ArrowUpRight,
  Bot,
  ClipboardList,
  Ellipsis,
  FileText,
  FolderOpen,
  Globe,
  Maximize2,
  MessageSquare,
  MessageSquareDashed,
  MessagesSquare,
  Minimize2,
  Network,
  PanelRightClose,
  Pin,
  PinOff,
  Plus,
  Route,
  Rows2,
  Settings2,
  SquareTerminal,
  Users,
  X,
} from "lucide-react";
import { createContext, use, useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import { t } from "@/i18n";
import { type OpName } from "@/engine";
import { IconButton } from "@/kit/button";
import { cx } from "@/kit/cx";
import { ContextMenu, Menu, type MenuItem } from "@/kit/menu";
import { type Drop, type Notes, type PanelTab, type usePanelLayout } from "./panel-layout";
import { go } from "./router";

// Only views that can be revisited by reference. In particular, never retain a
// setup link, approval, secret input or an arbitrary query string in a tab.
type TabKind = {
  icon: typeof FileText;
  read: OpName;
  owner?: boolean;
  returnToPicker?: boolean;
  unavailable?: { title: string; message: string };
};
const kinds = new Map<string, TabKind>([
  ["file", { icon: FileText, read: "files.preview" }],
  ["workspace-files", { icon: FolderOpen, read: "files.list" }],
  ["task", { icon: ClipboardList, read: "tasks.get" }],
  ["run", { icon: Route, read: "runs.get" }],
  ["agent", { icon: Bot, read: "agents.list" }],
  ["conversation", { icon: MessageSquare, read: "conversations.get" }],
  ["chat-threads", { icon: MessagesSquare, read: "conversations.list" }],
  ["browser-tab", { icon: Globe, read: "browser.tab" }],
  ["agent-terminal", { icon: SquareTerminal, read: "terminals.get" }],
  ["agent-settings", { icon: Settings2, read: "agents.get" }],
  [
    "channel-settings",
    {
      icon: Settings2,
      // The panel checks settings and shared-memory permissions separately.
      read: "conversations.get",
      returnToPicker: true,
      unavailable: { title: "Team chat settings", message: "Team chat settings are unavailable here." },
    },
  ],
  [
    "provider-helper",
    {
      icon: Network,
      read: "messages.get",
      returnToPicker: true,
      unavailable: { title: "Provider helper", message: "This helper report is unavailable in this chat." },
    },
  ],
  ["side-question", { icon: MessageSquareDashed, read: "conversations.side_question" }],
  ["helpers", { icon: Users, read: "runs.helpers" }],
  ["chat-panes", { icon: Plus, read: "conversations.get" }],
]);
export function tabKind(kind: string) {
  return kinds.get(kind);
}

type Tools = {
  close: (destination?: "chat") => void;
  visible: boolean;
  kept: boolean;
  full: boolean;
  toggle: () => void;
  label: (name: string) => void;
  notes?: Notes;
  save: (note: Notes) => void;
  clearNote: (revision: string) => void;
};
export const PanelTools = createContext<Tools | null>(null);

/** Working text and selections. Per tab, in memory and only in this window. */
export function usePanelNotes() {
  return use(PanelTools);
}

export function KeepButton({ name }: { name?: string | null }) {
  const tools = use(PanelTools);
  const label = tools?.label;
  const title = name?.trim().slice(0, 140);
  useLayoutEffect(() => {
    if (title) label?.(title);
  }, [label, title]);
  if (!tools || !title) return null;
  const full = !tools.kept && tools.full;
  return (
    <IconButton
      size="sm"
      pressed={tools.kept}
      icon={tools.kept ? PinOff : Pin}
      label={
        tools.kept
          ? t("Stop keeping this tab")
          : full
            ? t("Remove a kept tab to make room")
            : t("Keep this tab")
      }
      disabled={full}
      onClick={tools.toggle}
    />
  );
}

function dropAt(e: PointerEvent, panel: HTMLElement | null, allows: (to: Drop) => boolean): Drop | undefined {
  const hit = document.elementFromPoint(e.clientX, e.clientY);
  const group = hit?.closest<HTMLElement>("[data-panel-group]");
  if (!group || !panel?.contains(group)) return;
  const id = Number(group.dataset.panelGroup);
  const tab = hit?.closest<HTMLElement>("[data-panel-tab]")?.dataset.panelTab;
  const box = group.getBoundingClientRect();
  if (!tab && group.dataset.panelBody !== undefined) {
    const edgeHeight = Math.min(44, box.height / 4);
    const edge =
      e.clientY < box.top + edgeHeight ? "top" : e.clientY > box.bottom - edgeHeight ? "bottom" : undefined;
    if (edge && allows({ group: id, edge })) return { group: id, edge };
  }
  const to: Drop = { group: id, tab };
  if (allows(to)) return to;
}

type StripProps = {
  body: string;
  tabs: PanelTab[];
  active: string;
  group: number;
  order?: number;
  layout: ReturnType<typeof usePanelLayout>;
  desktop?: {
    row: number;
    mark: Drop | undefined;
    markDrop: (mark?: Drop) => void;
    maximized: boolean;
    maximize: () => void;
    collapse: () => void;
  };
  focus: (id: string | null) => void;
  close: (id: string) => void;
  add?: (id: string) => void;
  announce: (message: string) => void;
};

export function PanelStrip({
  body,
  tabs,
  active,
  group,
  order,
  layout,
  desktop,
  focus,
  close,
  add,
  announce,
}: StripProps) {
  const buttons = useRef<HTMLDivElement>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const drag = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  // The DOM is already mounted when a drag starts, even on the first render of a panel.
  const findDrop = (e: PointerEvent, id: string) =>
    dropAt(e, buttons.current?.closest<HTMLElement>("[data-panel]") ?? null, (to) => layout.canDrop(id, to));
  const name = (tab: PanelTab) =>
    tab.title ?? t(tab.key.startsWith("chat-panes:") ? "Add a side tab" : "Details");
  const choose = (id: string) => {
    layout.select(id);
    focus(id);
  };
  const move = (id: string, to: Drop) => {
    if (!layout.canDrop(id, to)) return;
    const from = layout.groups.find((g) => g.tabs.some((tab) => tab.key === id))!;
    const title = name(from.tabs.find((tab) => tab.key === id)!);
    layout.move(id, to);
    focus(id);
    if (from.id === to.group && to.tab && !to.edge)
      announce(
        t("Moved {name} to position {n}", {
          name: title,
          n: from.tabs.findIndex((tab) => tab.key === to.tab) + 1,
        }),
      );
    else announce(t("Moved {name} to another group", { name: title }));
  };
  const items = (id: string): MenuItem[] => {
    const index = tabs.findIndex((tab) => tab.key === id);
    const from = layout.groups.findIndex((g) => g.tabs.some((tab) => tab.key === id));
    const own = layout.groups[from]!.id;
    const option = (label: string, icon: typeof ArrowLeft, to: Drop | undefined) => ({
      label,
      icon,
      disabled: !to || !layout.canDrop(id, to),
      onSelect: () => to && move(id, to),
    });
    const above = layout.groups[from - 1];
    const below = layout.groups[from + 1];
    return [
      option(t("Move tab left"), ArrowLeft, { group: own, tab: tabs[index - 1]?.key }),
      option(t("Move tab right"), ArrowRight, { group: own, tab: tabs[index + 1]?.key }),
      desktop && "separator",
      desktop && option(t("Split down"), Rows2, { group: own, edge: "bottom" }),
      desktop && option(t("Move tab to group above"), ArrowUp, above && { group: above.id }),
      desktop && option(t("Move tab to group below"), ArrowDown, below && { group: below.id }),
      desktop && {
        label: desktop.maximized ? t("Restore side panel") : t("Maximize side panel"),
        icon: desktop.maximized ? Minimize2 : Maximize2,
        onSelect: desktop.maximize,
      },
      "separator",
      id.startsWith("conversation:") &&
        !!tabs[index]?.title && {
          label: t("Open in chat"),
          icon: ArrowUpRight,
          onSelect: () => {
            layout.close(id);
            go("/chat/" + encodeURIComponent(id.slice("conversation:".length)));
          },
        },
      { label: t("Close tab"), icon: X, onSelect: () => close(id) },
      {
        label: t("Close other tabs"),
        disabled: layout.groups.length === 1 && tabs.length < 2,
        onSelect: () => {
          layout.only(id);
          focus(id);
        },
      },
      { label: t("Close all side tabs"), onSelect: layout.clear },
      desktop && {
        label: t("Hide side panel"),
        icon: PanelRightClose,
        onSelect: desktop.collapse,
      },
      add &&
        !id.startsWith("chat-panes:") && { label: t("Add a side tab"), icon: Plus, onSelect: () => add(id) },
    ];
  };
  useLayoutEffect(() => {
    buttons.current
      ?.querySelector('[aria-selected="true"]')
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [active]);
  const options = order ? t("Side tab options, group {n}", { n: order }) : t("Side tab options");
  return (
    <div
      className={cx(
        "flex min-w-0 shrink-0 items-center gap-1 border-b border-line bg-inner px-2 py-1",
        desktop?.mark?.group === group && !desktop.mark.tab && !desktop.mark.edge && "bg-accent-soft",
      )}
      data-panel-group={group}
      data-panel-strip={desktop ? "" : undefined}
      style={desktop ? { gridRow: desktop.row, gridColumn: 1 } : undefined}
    >
      <div
        className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto"
        role="tablist"
        aria-label={order ? t("Side tabs, group {n}", { n: order }) : t("Side tabs")}
        ref={buttons}
      >
        {tabs.map((tab, i) => {
          const { key, kept } = tab;
          const Icon = kinds.get(key.slice(0, key.indexOf(":")))?.icon;
          const selected = key === active;
          const title = name(tab);
          const duplicate = tabs.filter((other) => name(other) === title).length > 1;
          const label = duplicate ? title + " · " + (i + 1) : title;
          return (
            <ContextMenu key={key} items={items(key)}>
              <button
                type="button"
                role="tab"
                id={body + "-tab-" + i}
                data-panel-tab={key}
                aria-selected={selected}
                aria-controls={selected ? body : undefined}
                tabIndex={selected ? 0 : -1}
                title={label}
                className={cx(
                  "flex h-8 max-w-40 shrink-0 select-none items-center gap-1.5 rounded-md border border-transparent px-2 text-sm focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-focus touch:h-10",
                  selected ? "border-line bg-surface font-medium shadow-sm" : "text-fg2 hover:bg-hover",
                  desktop?.mark?.tab === key && "border-accent! bg-accent-soft!",
                  desktop && tab.title && "cursor-grab active:cursor-grabbing",
                )}
                onClick={(e) => {
                  if (!e.detail || !drag.current?.moved) choose(key);
                }}
                onPointerDown={(e) => {
                  drag.current = null;
                  if (!desktop || !tab.title || e.pointerType === "touch" || e.button !== 0) return;
                  drag.current = { x: e.clientX, y: e.clientY, moved: false };
                  e.currentTarget.setPointerCapture(e.pointerId);
                }}
                onPointerMove={(e) => {
                  const start = drag.current;
                  if (!start || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
                  start.moved ||= Math.hypot(e.clientX - start.x, e.clientY - start.y) >= 5;
                  if (start.moved) desktop?.markDrop(findDrop(e, key));
                }}
                onPointerUp={(e) => {
                  if (!drag.current?.moved) return;
                  const to = findDrop(e, key);
                  desktop?.markDrop();
                  if (to) move(key, to);
                }}
                onPointerCancel={() => {
                  drag.current = null;
                  desktop?.markDrop();
                }}
                onLostPointerCapture={() => desktop?.markDrop()}
                onKeyDown={(e) => {
                  if (e.altKey || e.ctrlKey || e.metaKey) return;
                  const by = e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0;
                  if (by && e.shiftKey) {
                    const own = layout.groups.find((g) => g.tabs.some((t) => t.key === key))!;
                    move(key, { group: own.id, tab: tabs[i + by]?.key });
                  } else if (by) choose(tabs[(i + by + tabs.length) % tabs.length]!.key);
                  else if (e.key === "Home") choose(tabs[0]!.key);
                  else if (e.key === "End") choose(tabs.at(-1)!.key);
                  else if (e.key === "Delete") close(key);
                  else return;
                  e.preventDefault();
                }}
              >
                {Icon && <Icon size={14} aria-hidden className="shrink-0" />}
                <bdi className="truncate">{label}</bdi>
                {kept && <Pin size={11} aria-hidden className="shrink-0 text-accent-text" />}
              </button>
            </ContextMenu>
          );
        })}
      </div>
      <Menu
        label={options}
        open={menuOpen}
        onOpenChange={setMenuOpen}
        trigger={<IconButton plainTip icon={Ellipsis} label={options} size="sm" />}
        items={items(active)}
      />
    </div>
  );
}
