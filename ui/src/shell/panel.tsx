/**
 * The right-hand panel: opened things beside the work instead of replacing it. It is part of the
 * address (`?panel=task:tsk_1`), so it survives reload and opens in other windows.
 */
import { createPortal } from "react-dom";
import { Maximize2, PanelRightOpen, X } from "lucide-react";
import {
  Component,
  type ReactNode,
  Suspense,
  use,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useState,
  useRef,
} from "react";
import { KeepButton, PanelStrip, PanelTools, tabKind } from "./panel-tabs";
import { type Drop, type PanelMemory, type PanelTab, usePanelLayout } from "./panel-layout";
import { PanelSplitGrid } from "./panel-split-grid";
import { may } from "./role";
import { t } from "@/i18n";
import type { Me } from "@/contracts";
import { IconButton } from "@/kit/button";
import { cx } from "@/kit/cx";
import { useShortcut } from "@/kit/keys";
import { DialogScope, Sheet } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { ReadingPane } from "@/kit/reading-pane";
import { Resizer } from "@/kit/split";
import { Empty, ErrorNote, Waiting } from "@/kit/states";
import { useStore } from "@/kit/store";
import { panelFor } from "./features";
import { useRoomy } from "./layout";
import { go, useQueryValue } from "./router";
import type { TemporaryPanes } from "./panel-scope";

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

function resolve(value: string | null) {
  const at = value?.indexOf(":") ?? -1;
  const kind = at > 0 ? value!.slice(0, at) : "";
  const id = at > 0 ? value!.slice(at + 1) : "";
  return { found: id ? panelFor(kind) : undefined, kind, id };
}

export function WindowPanels({
  restoreTarget,
  me,
  memory,
  temporary,
  chat,
}: {
  restoreTarget?: HTMLSpanElement | null;
  me?: Me;
  memory: PanelMemory;
  temporary: TemporaryPanes;
  chat?: string;
}) {
  const [value, navigate] = useQueryValue("panel");
  const { found, kind, id } = resolve(value);
  const ephemeral = kind === "side-question";
  const tab = tabKind(kind);
  const choosing = kind === "chat-panes" && chat === id;
  const launch = value ? temporary.get(value) : undefined;
  const allowed =
    !tab || (may(me, tab.read) && (!(tab.owner || found?.feature.ownerOnly) || me?.role === "owner"));
  const eligible = (found || launch) && tab && allowed && (kind !== "chat-panes" || choosing) ? value : null;
  const layout = usePanelLayout(eligible, navigate, memory, !!chat);
  const wide = useRoomy();
  // A form opened from a tab lives in that tab, even when its dialog is portalled.
  // Keep the underlying layout until the last form closes. No draft leaves the
  // component or survives a change to the reader or workspace.
  const [held, hold] = useState<{ roomy: boolean; count: number }>();
  const roomy = held?.roomy ?? wide;
  const keepLayout = useCallback(() => {
    hold((v) => ({ roomy, count: (v?.count ?? 0) + 1 }));
    return () => hold((v) => (v && v.count > 1 ? { ...v, count: v.count - 1 } : undefined));
  }, [roomy]);
  const width = useStore(prefs, (p) => p.panelWidth);
  const outer = useRef<HTMLElement>(null);
  const sheetBody = useRef<HTMLDivElement>(null);
  const reopen = useRef<HTMLButtonElement>(null);
  const prefix = useId();
  const [max, limit] = useState(880);
  const [maximize, setMaximize] = useState(false);
  const [mark, markDrop] = useState<Drop>();
  const [announcement, announce] = useState("");
  const visible = Boolean(value && (!ephemeral || (launch && allowed)));
  const maximized = Boolean(eligible && roomy && maximize);
  if (!visible && maximize) setMaximize(false);
  useLayoutEffect(() => {
    if (ephemeral && (!launch || !allowed)) closePanel();
    temporary.prune(new Set(layout.groups.flatMap((group) => group.tabs.map((tab) => tab.key))));
  }, [ephemeral, launch, allowed, layout.groups, temporary]);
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
  const close = (id = eligible, destination?: "chat") => {
    if (id) {
      const opener = temporary.get(id)?.opener;
      const showPicker =
        !destination && chat && may(me, "conversations.get") && tabKind(resolve(id).kind)?.returnToPicker;
      const next = layout.close(id, showPicker ? "chat-panes:" + chat : undefined);
      if (next) focus(next);
      else if (opener) requestAnimationFrame(() => opener.isConnected && opener.focus());
    } else closePanel();
  };
  const collapse = () => {
    navigate(null);
    requestAnimationFrame(() => reopen.current?.focus());
  };
  const add =
    chat && may(me, "conversations.get") && !layout.full
      ? (id: string) => {
          const current = layout.groups.flatMap((group) => group.tabs).find((tab) => tab.key === id);
          layout.select(id);
          if (current?.title && !current.kept) layout.toggle(id);
          openPanel("chat-panes", chat);
        }
      : undefined;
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
  if (!visible) {
    if (!layout.last) return null;
    const restore = (
      <IconButton
        ref={reopen}
        icon={PanelRightOpen}
        size="sm"
        label={t("Show side panel")}
        onClick={() => {
          layout.select(layout.last!);
          focus(layout.last!);
        }}
      />
    );
    // Place the control beside page actions, never over a message. The
    // dock and screens without a PageBar still get a separate control.
    return restoreTarget ? (
      createPortal(restore, restoreTarget)
    ) : (
      <div className="shrink-0 self-start p-1">{restore}</div>
    );
  }

  const panel = (tab: PanelTab, name: string, group: number, index: number, row?: number, hidden = false) => (
    <div
      key={tab.key}
      hidden={hidden}
      inert={hidden}
      className={cx(
        "relative min-h-0 min-w-0 flex-1",
        row !== undefined && layout.groups.length > 1 && "overflow-clip",
      )}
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
          close: (destination) => close(tab.key, destination),
          visible: !hidden,
          kept: tab.kept,
          full: layout.full,
          toggle: () => layout.toggle(tab.key),
          label: (title) => layout.label(tab.key, title),
          notes: layout.notes.get(tab.key),
          save: (note) => layout.save(tab.key, note),
          clearNote: (revision) => layout.clearNote(tab.key, revision),
        }}
      >
        <PanelContent value={tab.key} temporary={temporary.get(tab.key)} />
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
  const unavailable = me && !allowed && tab?.unavailable;
  const Denied = me && !allowed && found?.feature.PanelDenied;
  let body = (
    <div className="min-h-0 flex-1">
      {unavailable ? (
        <Panel title={t(unavailable.title)}>
          <Empty title={t(unavailable.message)} />
        </Panel>
      ) : Denied ? (
        <Panel title={t(found!.feature.title)}>
          <Denied />
        </Panel>
      ) : (
        <PanelContent
          key={value}
          value={allowed || kind === "agent-terminal" ? value : null}
          temporary={allowed ? launch : undefined}
        />
      )}
    </div>
  );
  if (eligible && roomy) {
    const groups = layout.groups;
    const showTabs = (tabs: PanelTab[]) => groups.length > 1 || tabs.length > 1 || !!tabs[0]?.title;
    body = (
      <PanelSplitGrid groups={groups} prefix={prefix}>
        {(divider) => (
          <>
            {/* Bodies stay keyed siblings so a move leaves the active form mounted. */}
            {groups.flatMap(({ id, tabs, active }, i) => {
              const named = showTabs(tabs);
              return [
                named && (
                  <PanelStrip
                    key={id}
                    body={prefix + id}
                    group={id}
                    order={groups.length > 1 ? i + 1 : undefined}
                    desktop={{
                      row: i * 3 + 1,
                      mark,
                      markDrop,
                      maximized,
                      maximize: () => setMaximize((v) => !v),
                      collapse,
                    }}
                    {...{ tabs, active, layout, focus, close, add, announce }}
                  />
                ),
                ...tabs.map((tab, index) =>
                  tab.key === active
                    ? panel(tab, named ? prefix + id : "", id, index, i * 3 + 2)
                    : retain(tab) && panel(tab, "", id, index, undefined, true),
                ),
                divider(i),
              ];
            })}
            {status}
          </>
        )}
      </PanelSplitGrid>
    );
  } else if (eligible) {
    // The phone sheet shows one body and lets the person switch between all open tabs.
    const tabs = layout.groups.flatMap((g) => g.tabs);
    const index = tabs.findIndex((tab) => tab.key === eligible);
    const showTabs = tabs.length > 1 || !!tabs[index]?.title;
    body = (
      <div ref={sheetBody} className="flex min-h-0 flex-1 flex-col">
        {showTabs && (
          <PanelStrip
            body={prefix}
            group={0}
            active={eligible}
            {...{ tabs, layout, focus, close, add, announce }}
          />
        )}
        {tabs.map((tab, i) =>
          i === index
            ? panel(tab, showTabs ? prefix : "", 0, i)
            : retain(tab) && panel(tab, "", 0, i, undefined, true),
        )}
        {status}
      </div>
    );
  }
  body = <DialogScope value={keepLayout}>{body}</DialogScope>;
  if (!roomy)
    return (
      <Sheet open onOpenChange={(o) => !o && close()} title={launch?.title ?? t("Details")}>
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
        className="flex min-h-0 shrink-0 flex-col bg-surface"
        style={{ width: maximized ? "100%" : actual }}
      >
        {body}
      </aside>
    </>
  );
}

function retain(tab: PanelTab) {
  return /^(side-question|agent-settings|channel-settings):/.test(tab.key);
}

function PanelContent({
  value,
  temporary,
}: {
  value: string | null;
  temporary?: ReturnType<TemporaryPanes["get"]>;
}) {
  if (temporary)
    return (
      <Panel flush title={temporary.title} tabTitle={temporary.title}>
        {temporary.content}
      </Panel>
    );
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
    <IconButton
      icon={X}
      label={t("Close panel")}
      shortcut="escape"
      onClick={() => (tabs?.close ?? closePanel)()}
    />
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
        <ReadingPane title={title} className="px-5 py-4">
          {children}
        </ReadingPane>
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
