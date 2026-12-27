import {
  ArrowLeft,
  ArrowRight,
  Bot,
  ClipboardList,
  Ellipsis,
  FileText,
  Globe,
  MessageSquare,
  Pin,
  PinOff,
  Route,
  X,
} from "lucide-react";
import { createContext, use, useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { type OpName } from "@/engine";
import { IconButton } from "@/kit/button";
import { cx } from "@/kit/cx";
import { Menu } from "@/kit/menu";

// Only views that can be revisited by reference. In particular, never retain a
// setup link, approval, secret input or an arbitrary query string in a tab.
const kinds = new Map<string, { icon: typeof FileText; read: OpName }>([
  ["file", { icon: FileText, read: "files.preview" }],
  ["task", { icon: ClipboardList, read: "tasks.get" }],
  ["run", { icon: Route, read: "runs.get" }],
  ["agent", { icon: Bot, read: "agents.list" }],
  ["conversation", { icon: MessageSquare, read: "conversations.get" }],
  ["browser-tab", { icon: Globe, read: "browser.tab" }],
]);
export function tabRead(kind: string): OpName | undefined {
  return kinds.get(kind)?.read;
}
type Item = { key: string; title: string };
const limit = 6;
type Notes = Record<string, string>;
type Tools = {
  close: () => void;
  kept: boolean;
  full: boolean;
  toggle: (name: string) => void;
  label: (name: string) => void;
  notes?: Notes;
  save: (note: Notes) => void;
  clearNote: (revision: string) => void;
};
export const PanelTools = createContext<Tools | null>(null);

/** Text for the stopped-run form. Per tab, in memory and only in this window. */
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
      onClick={() => tools.toggle(title)}
    />
  );
}

/** The only address used is the active panel. Other tabs are bounded local
 * references, never hidden copies of editors, recordings or live browsers. */
export function usePanelTabs(key: string | null, go: (key: string | null) => void) {
  const [kept, setKept] = useState<Item[]>([]);
  const [shown, show] = useState<Item>();
  const active = kept.find((x) => x.key === key);
  const current = key ? (active ?? (shown?.key === key ? shown : { key, title: t("Details") })) : null;
  const [notes] = useState(() => new Map<string, Notes>());
  const label = useCallback(
    (title: string) => {
      if (!key) return;
      show((old) => (old?.key === key && old.title === title ? old : { key, title }));
      setKept((items) =>
        items.some((x) => x.key === key && x.title !== title)
          ? items.map((x) => (x.key === key ? { key, title } : x))
          : items,
      );
    },
    [key],
  );
  const keep = (title: string) => {
    if (!key) return;
    if (active) setKept(kept.filter((x) => x.key !== key));
    else if (kept.length < limit) setKept([...kept, { key, title }]);
  };
  const drop = (id: string) => {
    const rest = kept.filter((x) => x.key !== id);
    const i = kept.findIndex((x) => x.key === id);
    setKept(rest);
    if (id === key) go((i >= 0 ? rest[Math.max(0, i - 1)] : rest.at(-1))?.key ?? null);
  };
  const close = () => {
    if (key) drop(key);
    else go(null);
  };
  const only = () => {
    if (current) setKept(active ? [current] : []);
  };
  const clear = () => {
    setKept([]);
    go(null);
  };
  const move = (from: number, to: number) => {
    if (from < 0 || from >= kept.length || to < 0 || to >= kept.length || from === to) return;
    const next = kept.slice();
    next.splice(to, 0, next.splice(from, 1)[0]!);
    setKept(next);
  };
  const panel = useId();
  const strip =
    current && kept.length > 0 ? <Strip {...{ panel, kept, current, move, go, drop, only, clear }} /> : null;
  const save = useCallback(
    (note: Notes) => {
      if (!key) return;
      notes.delete(key);
      if (![note.note, note.turns, note.tokens, note.minutes, note.dollars].some(Boolean)) return;
      // Keep interrupted writing even when it belonged to the temporary tab.
      // Bound its lifetime to this reader's visit and never evict a kept note.
      notes.set(key, note);
      if (notes.size > limit + 1) {
        const oldest = [...notes.keys()].find((id) => id !== key && !kept.some((x) => x.key === id));
        if (oldest) notes.delete(oldest);
      }
    },
    [notes, key, kept],
  );
  const clearNote = useCallback(
    (revision: string) => {
      if (key && notes.get(key)?.revision === revision) notes.delete(key);
    },
    [notes, key],
  );
  const tools = key
    ? {
        close,
        kept: !!active,
        full: kept.length === limit,
        toggle: keep,
        label,
        notes: notes.get(key),
        save,
        clearNote,
      }
    : null;
  return { strip, tools, close, panel };
}

type StripProps = {
  panel: string;
  kept: Item[];
  current: Item;
  move: (from: number, to: number) => void;
  go: (id: string) => void;
  drop: (id: string) => void;
  only: () => void;
  clear: () => void;
};
function Strip({ panel, kept, current, move, go, drop, only, clear }: StripProps) {
  const buttons = useRef<HTMLDivElement>(null);
  const active = kept.findIndex((x) => x.key === current.key);
  const list = active < 0 ? [...kept, current] : kept;
  const drag = useRef<{ index: number; x: number; to: number } | null>(null);
  const [mark, hover] = useState<number>();
  const [announcement, say] = useState("");
  const button = (index: number) =>
    buttons.current?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[index];
  const focus = (index: number) =>
    requestAnimationFrame(() => {
      const target = button(index);
      target?.focus({ preventScroll: true });
      target?.scrollIntoView({ block: "nearest", inline: "nearest" });
    });
  const choose = (i: number) => {
    const tab = list[i];
    if (tab) {
      go(tab.key);
      focus(i);
    }
  };
  const order = (from: number, to: number) => {
    if (!kept[from] || !kept[to] || from === to) return;
    move(from, to);
    focus(to);
    say(t("Moved {name} to position {n}", { name: kept[from].title, n: to + 1 }));
  };
  useLayoutEffect(() => {
    buttons.current
      ?.querySelector('[aria-selected="true"]')
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [current.key]);
  return (
    <div className="flex min-w-0 shrink-0 items-center gap-1 border-b border-line px-2 py-1 bg-inner">
      <div
        className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto"
        role="tablist"
        aria-label={t("Side tabs")}
        ref={buttons}
      >
        {list.map(({ key, title }, i) => {
          const Icon = kinds.get(key.slice(0, key.indexOf(":")))?.icon;
          const selected = key === current.key;
          const saved = i < kept.length;
          const name = list.filter((x) => x.title === title).length > 1 ? title + " · " + (i + 1) : title;
          return (
            <button
              key={key}
              type="button"
              role="tab"
              aria-selected={selected}
              aria-controls={selected ? panel : undefined}
              tabIndex={selected ? 0 : -1}
              title={name}
              className={cx(
                "flex shrink-0 max-w-40 items-center gap-1.5 px-2 h-8 rounded-md border border-transparent text-sm select-none touch:h-10 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-focus",
                selected ? "border-line bg-surface shadow-sm font-medium" : "text-fg2 hover:bg-hover",
                mark === i && "border-accent! bg-accent-soft!",
                saved && "cursor-grab active:cursor-grabbing",
              )}
              onClick={(e) => {
                if (e.detail && drag.current?.to !== undefined && drag.current.to !== drag.current.index) {
                  drag.current = null;
                  return;
                }
                choose(i);
              }}
              onPointerDown={(e) => {
                drag.current = null;
                if (!saved || e.pointerType === "touch" || e.button !== 0) return;
                drag.current = { x: e.clientX, index: i, to: i };
                e.currentTarget.setPointerCapture(e.pointerId);
              }}
              onPointerMove={(e) => {
                const d = drag.current;
                if (!d || !e.currentTarget.hasPointerCapture(e.pointerId) || Math.abs(e.clientX - d.x) < 5)
                  return;
                const target = document.elementFromPoint(e.clientX, e.clientY)?.closest('[role="tab"]');
                d.to = kept.findIndex((_, idx) => button(idx) === target);
                hover(d.to >= 0 ? d.to : undefined);
              }}
              onPointerUp={() => {
                const d = drag.current;
                hover(undefined);
                if (d && d.to !== d.index) order(d.index, d.to);
              }}
              onPointerCancel={() => {
                drag.current = null;
                hover(undefined);
              }}
              onKeyDown={(e) => {
                if (e.altKey || e.ctrlKey || e.metaKey) return;
                const by = e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0;
                if (by && e.shiftKey) order(i, i + by);
                else if (by) choose((i + by + list.length) % list.length);
                else if (e.key === "Home") choose(0);
                else if (e.key === "End") choose(list.length - 1);
                else if (e.key === "Delete") {
                  drop(key);
                  focus(Math.max(0, i - 1));
                } else return;
                e.preventDefault();
              }}
            >
              {Icon && <Icon size={14} aria-hidden className="shrink-0" />}
              <bdi className="truncate">{name}</bdi>
              {saved && <Pin size={11} aria-hidden className="shrink-0 text-accent-text" />}
            </button>
          );
        })}
      </div>
      <span role="status" className="sr-only">
        {announcement}
      </span>
      <Menu
        label={t("Side tab options")}
        trigger={<IconButton plainTip icon={Ellipsis} label={t("Side tab options")} size="sm" />}
        items={[
          {
            label: t("Move tab left"),
            icon: ArrowLeft,
            disabled: active <= 0,
            onSelect: () => order(active, active - 1),
          },
          {
            label: t("Move tab right"),
            icon: ArrowRight,
            disabled: active < 0 || active === kept.length - 1,
            onSelect: () => order(active, active + 1),
          },
          "separator",
          { label: t("Close other tabs"), disabled: list.length < 2, onSelect: only },
          { label: t("Close all side tabs"), icon: X, onSelect: clear },
        ]}
      />
    </div>
  );
}
