import { ManageOffers } from "@/features/connections/offer-management";
import { MeetingHost } from "@/features/chat/meeting-host";
import { DirectDrafts } from "@/features/chat/direct-drafts";
import { useComputerWindow } from "@/features/agents/computer-window";
import { ComputerFrame } from "@/features/agents/computer-rail";
import { useWorkspaceResult } from "@/features/agents/open-computer";
import { DesktopPages } from "@/features/dashboards/desktop-pages";
import { PlanNotice } from "@/features/billing/plan-notice";
import { JoinedNotices } from "@/features/home/joined-notices";
import { Menu as MenuIcon } from "lucide-react";
import { lazy, Suspense, useEffect, useState } from "react";
import {
  EngineProvider,
  type Conversation,
  WorkspaceProvider,
  setActionErrorHandler,
  useChosenWorkspace,
  useOp,
  useOperations,
  useStatus,
} from "@/engine";
import type { Workspace } from "@/contracts";
import { chatLinkParameter, chatLinkTarget } from "@/engine/chat-link";
import { usePrivateOnly } from "@/engine/network";
import { type Server, currentServer, recovering, servers, windowComputer } from "@/engine/servers";
import { t } from "@/i18n";
import { Logo } from "@/kit/logo";
import { Button } from "@/kit/button";
import { cx } from "@/kit/cx";
import { Offline, RecoverWindow } from "./connection";
import { stepRow, useShortcut } from "@/kit/keys";
import { ConfirmHost, Sheet, TipProvider } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { Resizer } from "@/kit/split";
import { Empty, Waiting } from "@/kit/states";
import { Dot } from "@/kit/status";
import { useStore } from "@/kit/store";

import { ToastHost, toastError } from "@/kit/toast";
import { type Area, useAreas } from "./areas";
import { Asleep } from "./asleep";
import { CommandKey, useCommands } from "./commands";
import { placeIn } from "./desktop";
import { DesktopBadge } from "./desktop-badge";
import { ActivityStripReporter } from "@/features/settings/activity-reporter";
import { listenToDesktopHistory } from "./desktop-history";
import { useDesktopMenu } from "./desktop-menu";
import { useDesktopRecentAgents } from "./desktop-recent-agents";
import { DeviceSignOut } from "./sign-out";
import { ConnectScreen } from "./connect";
import { Opening, ReturnHome } from "./opening";
import { Stranger } from "./stranger";
import { features, screenFor } from "./features";
import { KeysDialog } from "./keys-dialog";
import { useOwner } from "./role";
import { ui, useNarrow } from "./layout";
import { Guard, openPanel } from "./panel";
import { PanelSlot } from "./panel-scope";
import { Link, go, usePlace } from "./router";
import { SearchDialog } from "./search";
import { ActivitySwitcher } from "./activity-switcher";
import { macWindow, useSidebarMode } from "./sidebar-mode";
import { WindowNavigation } from "./window-navigation";
import { ComputerSwitcher } from "@/features/agents/computers";
import { NavContent, Sidebar } from "./sidebar";
import { ChatLinkGate } from "./chat-link-gate";

setActionErrorHandler((e) => {
  const approval = e.get("approval_id");
  toastError(
    e,
    approval ? { label: t("Open"), run: () => openPanel("approval", String(approval)) } : undefined,
  );
});

export function App() {
  const saved = useStore(servers);
  useStore(windowComputer);
  usePrivateOnly();
  // Words are read outside React, so a new language redraws everything.
  const language = useStore(prefs, (p) => p.language);
  const server = currentServer(saved);
  // Remount even on an ordinary token replacement without putting the
  // credential into React keys or component diagnostics.
  const [connection, setConnection] = useState({ server, revision: 0 });
  if (
    connection.server?.id !== server?.id ||
    connection.server?.url !== server?.url ||
    connection.server?.token !== server?.token
  )
    setConnection({ server, revision: connection.revision + 1 });
  const { path, query } = usePlace();
  const shared = query.has(chatLinkParameter);
  return (
    <TipProvider key={language}>
      <ComputerFrame server={server}>
        {!server && recovering() ? (
          <RecoverWindow saved={saved.servers} />
        ) : shared ? (
          <ChatLinkGate
            key={connection.revision}
            target={chatLinkTarget(path, query)}
            current={server}
            saved={saved.servers}
          >
            {(workspace, archived) => <WorkspaceDesk workspace={workspace} shared archived={archived} />}
          </ChatLinkGate>
        ) : server ? (
          <EngineProvider key={connection.revision} server={server}>
            <Gate server={server} />
          </EngineProvider>
        ) : (
          <ConnectScreen />
        )}
      </ComputerFrame>
      <ToastHost />
      <ConfirmHost />
      <Stranger />
    </TipProvider>
  );
}

/** Connected, known to the engine, and with a workspace open. */
function Gate({ server }: { server: Server }) {
  const status = useStatus();
  const workspaces = useOp("workspaces.list", {});
  const operations = useOperations();
  const owner = useOwner();
  const [chosen] = useChosenWorkspace();
  if (status.state === "denied")
    return (
      <ConnectScreen denied={{ ...server, message: status.message, incompatible: status.incompatible }} />
    );
  const active = workspaces.data?.filter((w) => w.state === "active");
  const workspace = active?.find((w) => w.id === chosen) ?? active?.[0];
  if (workspace) return <WorkspaceDesk workspace={workspace} />;
  if (status.state === "online" && active?.length === 0 && !workspaces.error)
    return (
      <main className="mx-auto flex h-full max-w-sm flex-col items-center justify-center gap-3 px-6 text-center">
        <Logo size={36} />
        <h1 className="font-medium">{t("No workspaces available")}</h1>
        {owner === true ? (
          <>
            <ManageOffers />
            <DesktopPages labeled />
          </>
        ) : owner === false ? (
          <p className="text-fg2">
            {t("Ask the owner to share a workspace with this device, then try again.")}
          </p>
        ) : null}
        <Button busy={workspaces.isFetching} onClick={() => void workspaces.refetch()}>
          {t("Try now")}
        </Button>
        <DeviceSignOut />
        <ReturnHome server={server} />
      </main>
    );
  const unavailable = operations.data && !operations.data.has("workspaces.list");
  const error =
    workspaces.error ??
    operations.error ??
    (unavailable
      ? new Error(t("These versions of Chausar cannot connect. Update the app and server."))
      : null);
  return (
    <Opening
      server={server}
      error={error}
      retry={() => void (operations.error || unavailable ? operations : workspaces).refetch()}
    />
  );
}

const SharedArchive = lazy(() => import("@/features/chat/shared-archive"));

function WorkspaceDesk({
  workspace,
  shared,
  archived,
}: {
  workspace: Workspace;
  shared?: boolean;
  archived?: Conversation;
}) {
  return (
    <WorkspaceProvider workspace={workspace}>
      <DesktopBadge />
      <ActivityStripReporter />
      {archived ? (
        <Suspense fallback={<Waiting />}>
          <SharedArchive chat={archived} />
        </Suspense>
      ) : (
        <>
          <JoinedNotices />
          <DirectDrafts key={workspace.id}>
            <MeetingHost>{shared ? <Desk shared /> : <Shell />}</MeetingHost>
          </DirectDrafts>
        </>
      )}
    </WorkspaceProvider>
  );
}

const AgentDock = lazy(() => import("@/features/chat/dock"));
const IncomingAgentCall = lazy(() =>
  import("@/features/chat/incoming-call").then((m) => ({ default: m.IncomingAgentCall })),
);
const never = () => false;
/** The first start has the window to itself. Everything else comes after it. */
function Shell() {
  const first = features.find((f) => f.first)?.first;
  const useNeeded = first?.useNeeded ?? never;
  const decision = useNeeded();
  const status = useStatus();
  // Preserve the already open desk during a transport interruption. Role and
  // operation grants still clear immediately and must be read again on reconnect.
  const [lastDecision, setLastDecision] = useState(decision);
  if (decision !== undefined && lastDecision !== decision) setLastDecision(decision);
  const needed = decision ?? (lastDecision === false && status.state === "connecting" ? false : undefined);
  const { query } = usePlace();
  // Nothing for a moment is calmer than the app flashing past before the first start.
  if (needed === undefined) return status.state === "connecting" ? <Offline /> : null;
  if (needed && first) return <first.Screen />;
  return (
    <>
      {query.get("compact") === "1" ? (
        <Suspense fallback={<Waiting rows={3} />}>
          <AgentDock />
        </Suspense>
      ) : (
        <Desk />
      )}
      <Suspense fallback={null}>
        <IncomingAgentCall />
      </Suspense>
    </>
  );
}

function Desk({ shared = false }: { shared?: boolean }) {
  const narrow = useNarrow();
  const { sidebarWidth } = useStore(prefs);
  const { rail } = useSidebarMode();
  const mac = macWindow();
  // The full Mac sidebar fits navigation alongside the native buttons.
  // With only an icon strip or a drawer, let the controls span the window.
  const toolbar = (mac && rail) || (narrow && window.__CHAUSAR__?.platform === "desktop");
  const navOpen = useStore(ui, (v) => v.nav);
  const commands = useCommands();
  useEffect(listenToDesktopHistory, []);
  useDesktopMenu(commands);
  useDesktopRecentAgents(shared);
  useComputerWindow(shared);
  const areas = useAreas();
  const listKey = () => !document.hidden && !document.querySelector("[data-shortcut-recording]");
  useShortcut("j", () => stepRow(1), true, listKey);
  useShortcut("k", () => stepRow(-1), true, listKey);
  const { path } = usePlace();
  const result = useWorkspaceResult();
  const online = useStatus().state === "online";
  const resultToFocus = online && result?.valid ? result.id : undefined;
  useEffect(() => {
    if (!resultToFocus) return;
    const frame = requestAnimationFrame(() => {
      if (!document.querySelector('[role="dialog"]:not([data-state="closed"]), [role="alertdialog"]'))
        document.getElementById("main")?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [resultToFocus]);
  useEffect(() => ui.set((v) => ({ ...v, nav: false })), [path]);
  return (
    <>
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:fixed focus:left-2 focus:top-12 focus:z-50 focus:rounded-md focus:bg-surface focus:p-2"
      >
        {t("Skip to content")}
      </a>
      <div data-window-shell className="flex h-full min-h-0 flex-col">
        {toolbar && (
          <div
            data-window-chrome
            data-tauri-drag-region
            className={cx("flex min-h-[40px] shrink-0 items-center bg-inner pr-2", mac && "pl-[112px]")}
          >
            <WindowNavigation />
            <div className="min-w-2 flex-1 self-stretch" data-tauri-drag-region />
            {narrow && <ComputerSwitcher rail={false} />}
          </div>
        )}
        <div className="flex min-h-0 flex-1 narrow:flex-col">
          {!narrow && (
            <>
              <Sidebar rail={rail} width={sidebarWidth} />
              {rail ? (
                <div className="w-px shrink-0 bg-line" />
              ) : (
                <Resizer
                  side="left"
                  label={t("Sidebar width")}
                  value={sidebarWidth}
                  min={184}
                  max={340}
                  initial={224}
                  onChange={(w) => prefs.set((p) => ({ ...p, sidebarWidth: w }))}
                />
              )}
            </>
          )}
          <div data-window-content className="flex min-h-0 min-w-0 flex-1 flex-col">
            <Offline />
            <Asleep />
            {!shared && !narrow && online && path !== "/settings/billing" && <PlanNotice />}
            <div className="flex min-h-0 flex-1 has-[>[data-panel-maximized]]:[&>main]:hidden">
              {result && (!result.valid || !online) ? (
                <main id="main" tabIndex={-1} className="min-w-0 flex-1 outline-none">
                  {result.valid ? (
                    <Waiting className="mx-auto max-w-[47rem] px-6 pt-16" />
                  ) : (
                    <Empty
                      className="pt-[20vh]"
                      title={t("This workspace result is unavailable")}
                      action={<Button onClick={() => go("/")}>{t("Go to Home")}</Button>}
                    >
                      {t("Open Search to find it again.")}
                    </Empty>
                  )}
                </main>
              ) : (
                <PanelSlot>
                  <main id="main" tabIndex={-1} className="min-w-0 flex-1 outline-none">
                    <Screen path={path} />
                  </main>
                </PanelSlot>
              )}
            </div>
          </div>
          {narrow && !toolbar && <BottomBar />}
        </div>
      </div>
      {narrow && (
        <Sheet
          side="left"
          open={navOpen}
          onOpenChange={(nav) => ui.set((v) => ({ ...v, nav }))}
          title={t("Main")}
          className={cx("w-[min(18rem,92vw)]! bg-inner!", mac && "pt-[40px]")}
        >
          <NavContent desktop={!!window.__CHAUSAR__} sheet />
        </Sheet>
      )}
      <ActivitySwitcher />
      <SearchDialog />
      <KeysDialog />
      {commands.map((c) => (
        <CommandKey key={c.id} command={c} />
      ))}
      {areas.map((a) => a.Always && <a.Always key={a.id} />)}
    </>
  );
}

function Screen({ path }: { path: string }) {
  const found = screenFor(path);
  const { data: ops } = useOperations();
  const status = useStatus();
  const { query } = usePlace();
  const [seen, setSeen] = useState({ path, query });
  if (status.state === "online" && (seen.path !== path || seen.query !== query)) setSeen({ path, query });
  // A failed dynamic import is remembered for the rest of this visit. Defer a new
  // screen until its code and data are available again, leaving a way back.
  if (status.state === "connecting" && path !== seen.path) {
    const last = placeIn(seen.path + (seen.query.size ? "?" + seen.query.toString() : ""));
    return (
      <Empty
        className="pt-[20vh]"
        title={t("This page will open when Chausar reconnects")}
        action={
          last ? (
            <Button onClick={() => go(last, { replace: true })}>{t("Return to the open page")}</Button>
          ) : undefined
        }
      />
    );
  }
  if (!found)
    return (
      <Empty
        className="pt-[20vh]"
        title={t("There is nothing at this address")}
        action={<Button onClick={() => go("/")}>{t("Go to Home")}</Button>}
      />
    );
  const missing = ops && found.feature.needs.filter((n) => !ops.has(n));
  if (missing?.length)
    return (
      <Empty
        className="pt-[20vh]"
        title={t("{area} is not in this version of Chausar", { area: t(found.feature.title) })}
        action={<Button onClick={() => go("/")}>{t("Go to Home")}</Button>}
      >
        {t("Update the Chausar you are connected to, then open this again.")}
      </Empty>
    );
  return (
    <Guard key={found.pattern}>
      <Suspense fallback={<Waiting className="mx-auto max-w-[47rem] px-6 pt-16" />}>
        <found.Screen params={found.params} />
      </Suspense>
    </Guard>
  );
}

const none = () => 0;
function BottomBar() {
  const areas = useAreas().filter((a) => a.group === "top");
  const { path } = usePlace();
  // Writing needs the whole screen on a phone.
  if (/^\/chat\/.+/.test(path)) return null;
  return (
    <nav aria-label={t("Main")} className="pad-safe-bottom flex shrink-0 border-t border-line bg-inner">
      {areas.slice(0, 4).map((a) => (
        <BottomItem key={a.id} area={a} />
      ))}
      <button
        type="button"
        className={bottomLook(false)}
        onClick={() => ui.set((v) => ({ ...v, nav: true }))}
      >
        <MenuIcon size={20} strokeWidth={1.75} aria-hidden />
        {t("More")}
      </button>
    </nav>
  );
}
const bottomLook = (on: boolean) =>
  cx(
    "relative flex h-14 flex-1 flex-col items-center justify-center gap-0.5 text-xs",
    on ? "font-medium text-fg" : "text-fg2",
  );
function BottomItem({ area }: { area: Area }) {
  const useBadge = area.useBadge ?? none;
  const n = useBadge();
  return (
    <Link to={area.path} aria-current={area.active ? "page" : undefined} className={bottomLook(area.active)}>
      <area.icon size={20} strokeWidth={area.active ? 2 : 1.75} aria-hidden />
      {t(area.title)}
      {n > 0 && (
        <>
          <Dot className="absolute left-1/2 top-2 ml-2.5" />
          <span className="sr-only">{t("{n} need you", { n })}</span>
        </>
      )}
    </Link>
  );
}
