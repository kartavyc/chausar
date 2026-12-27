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
  useLayoutEffect,
  useState,
  useRef,
} from "react";
import { useCurrentServer, useWorkspace, useOp } from "@/engine";
import { KeepButton, PanelTools, usePanelTabs, tabRead } from "./panel-tabs";
import { useCan } from "./role";
import { t } from "@/i18n";
import { IconButton } from "@/kit/button";
import { useShortcut } from "@/kit/keys";
import { Sheet } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { Resizer } from "@/kit/split";
import { Empty, ErrorNote, Waiting } from "@/kit/states";
import { useStore } from "@/kit/store";
import { panelFor } from "./features";
import { useRoomy } from "./layout";
import { go, usePlace } from "./router";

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
  const me = useOp("people.me", {}, { topics: ["devices"] }).data;
  // Never share even a title with a different reader, grant set or workspace.
  return (
    <WindowPanels
      key={JSON.stringify([server.id, ws.id, me?.device_id, me?.role, me?.may, me?.workspaces])}
      owner={me?.role === "owner"}
    />
  );
}

function WindowPanels({ owner }: { owner: boolean }) {
  const { query } = usePlace();
  const roomy = useRoomy();
  const can = useCan();
  const width = useStore(prefs, (p) => p.panelWidth);
  const value = query.get("panel");
  const at = value?.indexOf(":") ?? -1;
  const kind = at > 0 ? value!.slice(0, at) : "";
  const id = at > 0 ? value!.slice(at + 1) : "";
  const found = id ? panelFor(kind) : undefined;
  const read = tabRead(kind);
  const eligible = found && (!found.feature.ownerOnly || owner) && read && can(read);
  const tabs = usePanelTabs(eligible ? value : null, (dest) => {
    if (!dest) {
      closePanel();
      return;
    }
    const next = new URLSearchParams(window.location.search);
    next.set("panel", dest);
    go(window.location.pathname + "?" + next, { replace: true });
  });
  const outer = useRef<HTMLElement>(null);
  const [max, limit] = useState(880);
  const visible = Boolean(value);
  useLayoutEffect(() => {
    const box = outer.current?.parentElement;
    if (!box || !roomy || !visible) return;
    const update = () => limit(Math.max(340, Math.min(880, box.clientWidth - 421)));
    const watch = new ResizeObserver(update);
    watch.observe(box);
    update();
    return () => watch.disconnect();
  }, [roomy, visible]);
  // Nested menus, voice and forms own the first Escape. On narrow windows
  // the sheet itself already handles the key and returns focus.
  useShortcut("escape", tabs.close, visible && roomy, (e) => {
    if (e.repeat) return false;
    return !document.querySelector('[role="dialog"],[role="alertdialog"],[role="menu"],[role="listbox"]');
  });
  useFocusBack(visible);
  if (!value) return null;
  const body = (
    <PanelTools value={tabs.tools}>
      {tabs.strip}
      <div
        className="min-h-0 flex-1"
        role={tabs.strip ? "tabpanel" : undefined}
        id={tabs.panel}
        aria-label={tabs.strip ? t("Details") : undefined}
      >
        {found ? (
          <Guard key={value}>
            <Suspense fallback={<Waiting className="px-5" />}>
              <found.Panel id={id} />
            </Suspense>
          </Guard>
        ) : (
          <Panel title={t("Details")}>
            <Empty title={t("This cannot be shown here yet")} />
          </Panel>
        )}
      </div>
    </PanelTools>
  );
  if (!roomy)
    return (
      <Sheet open onOpenChange={(o) => !o && tabs.close()} title={t("Details")}>
        {body}
      </Sheet>
    );
  const actual = Math.min(width, max);
  return (
    <>
      <Resizer
        side="right"
        label={t("Panel width")}
        value={actual}
        min={340}
        max={max}
        initial={Math.min(440, max)}
        onChange={(panelWidth) => prefs.set((p) => ({ ...p, panelWidth }))}
      />
      <aside
        ref={outer}
        data-panel
        aria-label={t("Details")}
        className="flex min-h-0 shrink-0 flex-col bg-bg"
        style={{ width: actual }}
      >
        {body}
      </aside>
    </>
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
