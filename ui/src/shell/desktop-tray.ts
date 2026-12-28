import { workspaceHere } from "@/engine";
import { currentServer, isOwnComputer, servers, windowComputer } from "@/engine/servers";
import { openWorkspaceResult } from "@/features/agents/open-computer";
import { go } from "./router";
import { canPickScreen } from "./screen-picker";

declare global {
  interface Window {
    __CHAUSAR_TRAY_WINDOW__?: boolean;
    __CHAUSAR_TRAY__?: { workspace?: unknown; screen?: unknown };
    __CHAUSAR_TRAY_SCREEN__?: boolean;
  }
}

/** The native window supplies the destination once. A URL cannot start a tray action. */
export function openDesktopTray() {
  const launch = window.__CHAUSAR_TRAY__;
  delete window.__CHAUSAR_TRAY__;
  const host = window.__CHAUSAR__;
  const server = currentServer(servers.get());
  if (
    !window.__CHAUSAR_TRAY_WINDOW__ ||
    !launch ||
    Object.keys(launch).length !== 1 ||
    host?.platform !== "desktop" ||
    !server ||
    !isOwnComputer(server.url) ||
    host.url !== server.url ||
    host.token !== server.token
  )
    return;
  if (launch.screen === true && canPickScreen()) {
    window.__CHAUSAR_TRAY_SCREEN__ = true;
    // Revoking or changing this login ends the tray prompt. Returning to the
    // same address must not re-arm it on a different connection.
    const changed = () => {
      const active = currentServer(servers.get());
      if (active?.url === host.url && active.token === host.token) return;
      delete window.__CHAUSAR_TRAY_SCREEN__;
      stopSelection();
      stopServers();
    };
    const stopSelection = windowComputer.subscribe(changed);
    const stopServers = servers.subscribe(changed);
    go("/chat/new", { replace: true });
  } else if (typeof launch.workspace === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(launch.workspace)) {
    openWorkspaceResult(
      { server, workspace: workspaceHere(server.id) },
      server,
      launch.workspace,
      "/settings/computer",
    );
  }
}
