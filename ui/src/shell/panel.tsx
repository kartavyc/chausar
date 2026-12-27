/**
 * The right-hand panel: opened things beside the work instead of replacing it. It is part of the
 * address (`?panel=task:tsk_1`), so it survives reload and opens in other windows.
 */
import { Maximize2, X } from "lucide-react";
import {
  Component,
  type ReactNode,
  Suspense,
  use,
  useEffect,
  useId,
  useLayoutEffect,
  useState,
  useRef,
} from "react";
import { useCurrentServer, useWorkspace, useOp } from "@/engine";
import { KeepButton, PanelStrip, PanelTools, tabRead } from "./panel-tabs";
import { type Drop, type PanelTab, usePanelLayout } from "./panel-layout";
import { may } from "./role";
import { t } from "@/i18n";
import type { Me } from "@/contracts";
import { IconButton } from "@/kit/button";
import { cx } from "@/kit/cx";
import { useShortcut } from "@/kit/keys";
import { Sheet } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { Resizer } from "@/kit/split";
import { Empty, ErrorNote, Waiting } from "@/kit/states";
import { useStore } from "@/kit/store";
import { panelFor } from "./features";
import { useRoomy } from "./layout";
import { go, useQueryValue } from "./router";

export function openPanel(kind: string, id: string) {
  const q = new URLSearchParams(window.location.search);
  q.set("panel", `${kind}:${id}`);
  go(`${window.location.pathname}?${q}`);
}
export function closePanel() {
  const q = new URLSearchParams(window.location.search);
  q.delete("panel");
  const s = q.toString();
  go(window.location.pathname + (s ? `?${s}` : ""), { replace: true });
}
export const canOpen = (kind: string) => panelFor(kind) !== undefined;

export function PanelSlot() {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const reader = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const me = reader.error ? undefined : reader.data;
  // Never share even a title with a different reader, grant set or workspace.
  return (
    <WindowPanels
      key={JSON.stringify([server.id, ws.id, me?.device_id, me?.role, me?.may, me?.workspaces, me?.agents])}
      me={me}
    />
  );
}

function resolve(value: string | null) {
  const at = value?.indexOf(":") ?? -1;
  const kind = at > 0 ? value!.slice(0, at) : "";
  const id = at > 0 ? value!.slice(at + 1) : "";
  return { found: id ? panelFor(kind) : undefined, kind, id };
}

function WindowPanels({ me }: { me?: Me }) {
  const [value, navigate] = useQueryValue("panel");
  const { found, kind } = resolve(value);
  const read = tabRead(kind);
  const allowed = !read || (may(me, read) && (!found?.feature.ownerOnly || me?.role === "owner"));
  const eligible = found && read && allowed ? value : null;
  const layout = usePanelLayout(eligible, navigate);
  const roomy = useRoomy();
  const width = useStore(prefs, (p) => p.panelWidth);
  const outer = useRef<HTMLElement>(null);
  const sheetBody = useRef<HTMLDivElement>(null);
  const prefix = useId();
  const [max, limit] = useState(880);
  const [maximize, setMaximize] = useState(false);
  const [mark, markDrop] = useState<Drop>();
  const [announcement, announce] = useState("");
  const visible = Boolean(value);
  const maximized = Boolean(eligible && roomy && maximize);
  if (!value && maximize) setMaximize(false);
  useLayoutEffect(() => {
    const box = outer.current?.parentElement;
    if (!box || !roomy || !visible) return;
    const update = () => limit(Math.max(340, Math.min(880, box.clientWidth - 421)));
    const watch = new ResizeObserver(update);
    watch.observe(box);
    update();
    return () => watch.disconnect();
  }, [roomy, visible]);

  const focus = (id: string | null) => {
    if (!id) return;
    requestAnimationFrame(() => {
      const parent = outer.current ?? sheetBody.current;
      const tab = Array.from(parent?.querySelectorAll<HTMLButtonElement>("[data-panel-tab]") ?? []).find(
        (button) => button.dataset.panelTab === id,
      );
      tab?.focus({ preventScroll: true });
      tab?.scrollIntoView({ block: "nearest", inline: "nearest" });
    });
  };
  const close = (id = eligible) => {
    if (id) focus(layout.close(id));
    else closePanel();
  };
  // Nested menus, voice and forms own the first Escape. On narrow windows
  // the sheet itself already handles the key and returns focus.
  useShortcut(
    "escape",
    () => {
      const group = document.activeElement?.closest<HTMLElement>("[data-panel-group]");
      const active = layout.groups.find((g) => String(g.id) === group?.dataset.panelGroup)?.active;
      close(eligible ? (active ?? eligible) : null);
    },
    visible && roomy,
    (e) => {
      if (e.repeat) return false;
      return !document.querySelector('[role="dialog"],[role="alertdialog"],[role="menu"],[role="listbox"]');
    },
  );
  useFocusBack(visible);
  if (!value) return null;

  const panel = (tab: PanelTab, name: string, group: number, index: number, row?: number) => (
    <div
      key={tab.key}
      className="relative min-h-0 min-w-0 flex-1"
      style={row ? { gridRow: row, gridColumn: 1 } : undefined}
      role={name ? "tabpanel" : undefined}
      id={name || undefined}
      aria-labelledby={name ? name + "-tab-" + index : undefined}
      data-panel-group={row ? group : undefined}
      data-panel-body={row ? "" : undefined}
      onFocusCapture={() => layout.point(tab.key)}
    >
      <PanelTools
        value={{
          close: () => close(tab.key),
          kept: tab.kept,
          full: layout.full,
          toggle: () => layout.toggle(tab.key),
          label: (title) => layout.label(tab.key, title),
          notes: layout.notes.get(tab.key),
          save: (note) => layout.save(tab.key, note),
          clearNote: (revision) => layout.clearNote(tab.key, revision),
        }}
      >
        <PanelContent value={tab.key} />
      </PanelTools>
      {row && mark?.group === group && !mark.tab && (
        <div
          aria-hidden
          className={cx(
            "pointer-events-none absolute inset-x-1 z-20 rounded-md border-2 border-dashed border-accent bg-accent-soft/35",
            mark.edge === "top" ? "top-1 h-8" : mark.edge === "bottom" ? "bottom-1 h-8" : "inset-y-1",
          )}
        />
      )}
    </div>
  );

  const status = (
    <span className="sr-only" role="status">
      {announcement}
    </span>
  );
  const Denied = me && !allowed && found?.feature.PanelDenied;
  let body = (
    <div className="min-h-0 flex-1">
      {Denied ? (
        <Panel title={t(found!.feature.title)}>
          <Denied />
        </Panel>
      ) : (
        <PanelContent key={value} value={allowed ? value : null} />
      )}
    </div>
  );
  if (eligible && roomy) {
    const groups = layout.groups;
    const showTabs = (tabs: PanelTab[]) => groups.length > 1 || tabs.length > 1 || !!tabs[0]?.title;
    body = (
      <div
        className="grid min-h-0 flex-1"
        style={{ gridTemplateRows: groups.map(() => "auto minmax(0, 1fr)").join(" ") }}
      >
        {groups.map(
          ({ id, tabs, active }, i) =>
            showTabs(tabs) && (
              <PanelStrip
                key={id}
                body={prefix + id}
                group={id}
                order={groups.length > 1 ? i + 1 : undefined}
                desktop={{ mark, markDrop, maximized, maximize: () => setMaximize((v) => !v) }}
                {...{ tabs, active, layout, focus, announce }}
              />
            ),
        )}
        {/* Keep the active bodies as keyed siblings. Moving one between rows leaves its form mounted. */}
        {groups.map(({ id, tabs, active }, i) => {
          const index = tabs.findIndex((tab) => tab.key === active);
          return panel(tabs[index]!, showTabs(tabs) ? prefix + id : "", id, index, (i + 1) * 2);
        })}
        {status}
      </div>
    );
  } else if (eligible) {
    // The phone sheet shows one body and lets the person switch between all open tabs.
    const tabs = layout.groups.flatMap((g) => g.tabs);
    const index = tabs.findIndex((tab) => tab.key === eligible);
    const showTabs = tabs.length > 1 || !!tabs[index]?.title;
    body = (
      <div ref={sheetBody} className="flex min-h-0 flex-1 flex-col">
        {showTabs && (
          <PanelStrip body={prefix} group={0} active={eligible} {...{ tabs, layout, focus, announce }} />
        )}
        {panel(tabs[index]!, showTabs ? prefix : "", 0, index)}
        {status}
      </div>
    );
  }
  if (!roomy)
    return (
      <Sheet open onOpenChange={(o) => !o && close()} title={t("Details")}>
        {body}
      </Sheet>
    );
  const actual = Math.min(width, max);
  return (
    <>
      {!maximized && (
        <Resizer
          side="right"
          label={t("Panel width")}
          value={actual}
          min={340}
          max={max}
          initial={Math.min(440, max)}
          onChange={(panelWidth) => prefs.set((p) => ({ ...p, panelWidth }))}
        />
      )}
      <aside
        ref={outer}
        data-panel
        data-panel-maximized={maximized || undefined}
        aria-label={t("Details")}
        className="flex min-h-0 shrink-0 flex-col bg-bg"
        style={{ width: maximized ? "100%" : actual }}
      >
        {body}
      </aside>
    </>
  );
}

function PanelContent({ value }: { value: string | null }) {
  const { found, id } = resolve(value);
  return found ? (
    <Guard key={value}>
      <Suspense fallback={<Waiting className="px-5" />}>
        <found.Panel id={id} />
      </Suspense>
    </Guard>
  ) : (
    <Panel title={t("Details")}>
      <Empty title={t("This cannot be shown here yet")} />
    </Panel>
  );
}

export function ClosePanelButton() {
  const tabs = use(PanelTools);
  return (
    <IconButton icon={X} label={t("Close panel")} shortcut="escape" onClick={tabs?.close ?? closePanel} />
  );
}

/**
 * When the panel closes and focus would be left nowhere (its opener was a menu item, or it was in
 * the panel), it goes back to the last place outside the panel, menus and windows that had it.
 */
function useFocusBack(open: boolean) {
  const last = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const note = (e: FocusEvent) => {
      const el = e.target as HTMLElement;
      if (!el.closest?.("[data-panel], [role=dialog], [role=menu]")) last.current = el;
    };
    document.addEventListener("focusin", note);
    return () => document.removeEventListener("focusin", note);
  }, []);
  useEffect(() => {
    if (open) return;
    const id = requestAnimationFrame(() => {
      const here = document.activeElement;
      if ((!here || here === document.body) && last.current?.isConnected) last.current.focus();
    });
    return () => cancelAnimationFrame(id);
  }, [open]);
}

/** What a side-panel view is made of: its own bar with a close button, then scrolling content. */
export function Panel({
  title,
  tabTitle,
  lead,
  actions,
  children,
  flush,
  openAs,
}: {
  title: string;
  tabTitle?: string | null;
  lead?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  flush?: boolean;
  /** The full screen for this thing, if it has one. */
  openAs?: string;
}) {
  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex h-12 shrink-0 items-center gap-2 border-b border-line pl-5 pr-2">
        {lead}
        <h2 className="min-w-0 flex-1 truncate font-semibold">{title}</h2>
        {actions}
        <KeepButton name={tabTitle} />
        {openAs && <OpenAs to={openAs} />}
        <ClosePanelButton />
      </header>
      {flush ? (
        <div className="min-h-0 flex-1">{children}</div>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">{children}</div>
      )}
    </div>
  );
}
const OpenAs = ({ to }: { to: string }) => (
  <IconButton icon={Maximize2} label={t("Open in full")} onClick={() => go(to)} />
);

/** One broken view must not take the app down. */
export class Guard extends Component<{ children: ReactNode }, { error: Error | null }> {
  override state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  override render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="mx-auto max-w-lg p-6">
        <ErrorNote
          error={{
            message: t("This part stopped working."),
            recovery: t("Try again. If it keeps happening, copy the details for whoever helps you."),
          }}
          onRetry={() => this.setState({ error: null })}
        />
        <details className="mt-2 text-sm text-fg2">
          <summary className="cursor-pointer">{t("Details")}</summary>
          <pre className="mt-1 whitespace-pre-wrap text-xs select-all">{this.state.error.message}</pre>
        </details>
      </div>
    );
  }
}
