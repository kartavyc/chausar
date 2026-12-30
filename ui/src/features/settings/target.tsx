import { type ReactNode, useEffect, useRef, useState } from "react";
import { useCurrentServer, useOp, useOperations, useStatus, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { backdrop } from "@/kit/backdrop";
import { useStore } from "@/kit/store";
import { cx, useNow } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { go, usePlace } from "@/shell/router";
import { places } from "./places";
import {
  type Availability,
  type Destination,
  type SettingName,
  destinations,
  setting,
  settingPath,
} from "./targets";

type NativeInvoke = (command: string, args?: unknown) => Promise<unknown>;
type NativeState = {
  key: string;
  appUpdates: boolean;
  activityStrip: boolean;
  keepAwake: boolean;
  desktopPageLaunchers: boolean;
  screenShortcut: boolean;
};

function isMacPlatform() {
  return typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
}

function invokeSafe(invoke: NativeInvoke, command: string, args?: unknown) {
  return Promise.resolve().then(() => (args === undefined ? invoke(command) : invoke(command, args)));
}

function isLocalhost(url: string) {
  return URL.canParse(url) && ["localhost", "127.0.0.1", "[::1]"].includes(new URL(url).hostname);
}

export function useSettingsAccess() {
  const can = useCan();
  const owner = useOwner();
  const ops = useOperations();
  const server = useCurrentServer();
  const status = useStatus();
  const workspace = useWorkspace();
  const now = useNow(true);
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] }).data;
  const invoke = (window.__TAURI__ as { core?: { invoke?: NativeInvoke } } | undefined)?.core?.invoke;
  const desktop = Boolean(invoke);
  const host = window.__CHAUSAR__;
  const desktopApp = Boolean(host);
  const desktopHost = Boolean(host && host.url === server.url && host.token === server.token);
  const desktopPageHost = Boolean(
    host?.platform === "desktop" &&
    URL.canParse(host.url) &&
    new URL(host.url).origin === server.url &&
    host.token === server.token,
  );
  const mac = isMacPlatform();
  const screenPicker = desktop && (window.__CHAUSAR_SCREEN_PICKER__ ?? mac);
  const localMacOwner = Boolean(
    mac && desktopHost && isLocalhost(server.url) && me?.role === "owner" && !me.device_id,
  );
  const has = (op: string) => Boolean(ops.data?.has(op) && can(op));
  const checkTeamPolicy =
    owner === true && has("devices.team_integration_policy") && has("devices.set_team_integration_policy");
  const checkTeamNaming = owner !== undefined && has("team_names.status");
  const checkClientKeys =
    owner === true &&
    desktopHost &&
    has("devices.client_key_settings") &&
    has("devices.set_client_request_limit");
  const teamPolicy = useOp(
    "devices.team_integration_policy",
    {},
    { enabled: checkTeamPolicy, topics: ["devices", "mcp_servers"] },
  );
  const teamNaming = useOp(
    "team_names.status",
    {},
    {
      enabled: checkTeamNaming,
      topics: ["account", "account_sessions", "devices", "team_names", "workspaces"],
    },
  );
  const clientKeys = useOp(
    "devices.client_key_settings",
    {},
    { enabled: checkClientKeys, topics: ["model_client_keys", "workspaces", "holds"] },
  );
  const probeKey = desktop
    ? JSON.stringify([
        host?.url ?? "",
        server.url,
        owner === true,
        localMacOwner,
        desktopPageHost,
        screenPicker,
        mac,
      ])
    : "";
  const [native, setNative] = useState<NativeState | null>(null);
  useEffect(() => {
    if (!invoke || !probeKey) return;
    let closed = false;
    const hindi = language() === "hi";
    const updates = invokeSafe(invoke, "desktop_update", { action: "status" }).then(
      (result) => {
        const value = result as { current?: unknown; enabled?: unknown } | undefined;
        return typeof value?.current === "string" && typeof value.enabled === "boolean";
      },
      () => false,
    );
    const strip =
      localMacOwner && host?.url
        ? invokeSafe(invoke, "activity_strip", { server: host.url, hindi }).then(
            (result) => typeof result === "boolean",
            () => false,
          )
        : Promise.resolve(false);
    const awake =
      mac && owner === true
        ? invokeSafe(invoke, "keep_awake").then(
            (result) => typeof (result as { active?: unknown } | undefined)?.active === "boolean",
            () => false,
          )
        : Promise.resolve(false);
    const launchers = desktopPageHost
      ? invokeSafe(invoke, "desktop_page_manage", { request: { kind: "supported" } }).then(
          (result) => result === true,
          () => false,
        )
      : Promise.resolve(false);
    const shortcut = screenPicker
      ? invokeSafe(invoke, "screen_shortcut").then(
          (result) => {
            const value = result as { combo?: unknown; enabled?: unknown } | undefined;
            return typeof value?.combo === "string" && typeof value.enabled === "boolean";
          },
          () => false,
        )
      : Promise.resolve(false);
    void Promise.all([updates, strip, awake, launchers, shortcut]).then(
      ([appUpdates, activityStrip, keepAwake, desktopPageLaunchers, screenShortcut]) => {
        if (!closed) {
          setNative({
            key: probeKey,
            appUpdates,
            activityStrip,
            keepAwake,
            desktopPageLaunchers,
            screenShortcut,
          });
        }
      },
    );
    return () => {
      closed = true;
    };
  }, [invoke, probeKey, host?.url, localMacOwner, mac, owner, desktopPageHost, screenPicker]);

  const currentNative = desktop && native?.key === probeKey ? native : null;
  const nativeReady = !desktop || currentNative !== null;
  const naming = teamNaming.data;
  const available: Record<Availability, boolean> = {
    online: status.state === "online",
    "active-workspace": workspace.state === "active",
    "app-updates": Boolean(currentNative?.appUpdates),
    "window-backdrop": useStore(backdrop).status !== "unsupported",
    "activity-strip": Boolean(currentNative?.activityStrip),
    "keep-awake": Boolean(currentNative?.keepAwake),
    "local-engines":
      status.state === "online" &&
      me?.host_owner === true &&
      host?.platform === "desktop" &&
      !window.__CHAUSAR_TRAY_WINDOW__ &&
      new URLSearchParams(window.location.search).get("compact") !== "1",
    "desktop-page-launchers": Boolean(currentNative?.desktopPageLaunchers),
    "screen-shortcut": Boolean(currentNative?.screenShortcut),
    "team-integration-policy": checkTeamPolicy && teamPolicy.data != null,
    "shared-workspace-naming": Boolean(
      checkTeamNaming &&
      naming &&
      (naming.can_manage || (naming.offer && (naming.offer.expires_at ?? 0) > now) || naming.grant),
    ),
    "script-access": status.state === "online" && me?.host_owner === true,
    "client-request-limit": checkClientKeys && clientKeys.data?.requests_per_hour != null,
  };
  const allowed = (
    d: Pick<
      Destination,
      | "title"
      | "owner"
      | "needs"
      | "desktop"
      | "desktopApp"
      | "desktopHost"
      | "mac"
      | "screenPicker"
      | "available"
    >,
  ) =>
    (!d.owner || owner === true) &&
    (!d.desktop || desktop) &&
    (!d.desktopApp || desktopApp) &&
    (!d.desktopHost || desktopHost) &&
    (!d.mac || mac) &&
    (!d.screenPicker || screenPicker) &&
    (!d.needs || d.needs.every((op) => has(op))) &&
    (!d.available || available[d.available]);
  return {
    ready:
      owner !== undefined &&
      !ops.isPending &&
      nativeReady &&
      (!checkTeamPolicy || !teamPolicy.isPending) &&
      (!checkTeamNaming || !teamNaming.isPending) &&
      (!checkClientKeys || !clientKeys.isPending),
    rows: destinations.filter(allowed),
    places: places.filter(
      (p) => allowed(p) && (!p.routeNeeds || p.routeNeeds.every((op) => ops.data?.has(op))),
    ),
  };
}

function focus(el: HTMLElement | null) {
  if (!el || el.isConnected === false) return false;
  const classes = el.className || el.getAttribute("class") || "";
  if (classes.includes("empty:hidden") && (el.childElementCount ?? el.childNodes.length) === 0) return false;
  // A repeat search can reach the same URL after the owner closed the section.
  const details = el.closest?.("details");
  if (details) details.open = true;
  el.focus({ preventScroll: true });
  if (document.activeElement !== el) return false;
  el.scrollIntoView?.({ block: "center" });
  return true;
}

export function goToSetting(name: SettingName) {
  const to = settingPath(name);
  if (window.location.pathname + window.location.search === to)
    focus(document.getElementById("setting-" + name));
  else go(to);
}

/** Retain the selected setting through late layout changes, until the owner interacts. */
export function followSetting(el: HTMLElement) {
  // Leave sections that were already open as the owner had them.
  const details = el.closest?.("details");
  const restoreClosed = details && !details.open;
  // The access list, async desktop probes and other rows above this one can arrive after mount.
  // Wait until the control renders, keep it visible, and cancel as soon as the person navigates.
  const content = el.closest?.("#page-scroll")?.firstElementChild;
  const resize =
    typeof ResizeObserver === "undefined"
      ? null
      : new ResizeObserver(() => {
          if (document.activeElement === el) el.scrollIntoView?.({ block: "center" });
        });
  let mutations: MutationObserver | null = null;
  let interrupted = false;
  const events = ["pointerdown", "keydown", "wheel", "touchstart"] as const;
  const onFocusIn = (event: Event) => {
    const target = event.target as Node | null;
    if (target && target !== el && !el.contains(target)) {
      interrupted = true;
      stop();
    }
  };
  const onInteract = () => {
    interrupted = true;
    stop();
  };
  const stop = () => {
    resize?.disconnect();
    mutations?.disconnect();
    mutations = null;
    for (const event of events) window.removeEventListener(event, onInteract);
    document.removeEventListener("focusin", onFocusIn);
    el.removeEventListener("blur", onInteract);
  };
  const attempt = () => {
    if (interrupted) return false;
    if (!focus(el)) return false;
    mutations?.disconnect();
    mutations = null;
    if (content && resize) resize.observe(content);
    el.addEventListener("blur", onInteract);
    return true;
  };

  for (const event of events) window.addEventListener(event, onInteract, { passive: true });
  document.addEventListener("focusin", onFocusIn);
  if (!attempt() && !interrupted && typeof MutationObserver !== "undefined") {
    mutations = new MutationObserver(() => {
      attempt();
    });
    mutations.observe(el, { childList: true, subtree: true });
  }
  return () => {
    stop();
    if (restoreClosed) details.open = false;
  };
}

/** Focus a labelled wrapper so the next Tab reaches the control without changing its value. */
export function SettingTarget({
  name,
  children,
  className,
}: {
  name: SettingName;
  children: ReactNode;
  className?: string;
}) {
  const row = setting(name)!;
  const here = usePlace();
  const active = here.path === "/settings/" + row.section && here.query.get("show") === name;
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (!active || !el) return;
    // Wait for the opening key or click to finish bubbling.
    let stop: (() => void) | undefined;
    const frame = requestAnimationFrame(() => {
      stop = followSetting(el);
    });
    return () => {
      cancelAnimationFrame(frame);
      stop?.();
    };
  }, [active]);
  return (
    <div
      id={"setting-" + name}
      ref={ref}
      role={active ? "group" : undefined}
      aria-label={active ? t(row.title) : undefined}
      tabIndex={active ? -1 : undefined}
      className={cx(
        "min-w-0",
        className,
        active && "rounded-lg bg-accent-soft ring-2 ring-accent ring-offset-4 ring-offset-surface",
      )}
    >
      {children}
    </div>
  );
}
