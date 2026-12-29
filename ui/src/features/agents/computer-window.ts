import { useLayoutEffect } from "react";
import type { Me } from "@/contracts";
import { useCurrentServer, useOp, useStatus, useWorkspace } from "@/engine";
import { engineFetch, privateOnly } from "@/engine/network";
import {
  type Server,
  currentServer,
  loginStillSaved,
  recovering,
  savedUnchanged,
  selectComputer,
  servers,
} from "@/engine/servers";
import { t } from "@/i18n";
import { toast } from "@/kit/toast";
import { go } from "@/shell/router";
import { availableComputers } from "./computer-list";

declare global {
  interface Window {
    __CHAUSAR_COMPUTER_WINDOWS__?: boolean;
  }
}
type Desktop = {
  webview?: { getCurrentWebview(): { label: string } };
  core?: { invoke(command: string, args: object): Promise<unknown> };
};

function bridge() {
  if (!window.__CHAUSAR_COMPUTER_WINDOWS__ || window.__CHAUSAR_TRAY_WINDOW__) return;
  const api = window.__TAURI__ as Desktop | undefined;
  const label = api?.webview?.getCurrentWebview().label;
  if (label && /^main(-\d+)?$/.test(label)) return api?.core?.invoke;
}

export function secondaryComputerWindow() {
  const api = window.__TAURI__ as Desktop | undefined;
  return !!bridge() && /^main-\d+$/.test(api?.webview?.getCurrentWebview().label ?? "");
}

export async function closeComputerWindow() {
  try {
    if (secondaryComputerWindow() && (await bridge()?.("computer_window", { action: "close" })) === "closed")
      return;
  } catch {
    // A failed close must not be retried on another window.
  }
  toast(t("Could not close this window. Try again."));
}

async function digest(parts: unknown[]) {
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(JSON.stringify(parts)));
  return Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

// A window label, server name or URL alone cannot identify a login.
export const computerKey = (s: Server) => digest(["chausar.computer.v1", s.url, s.token, s.login?.key]);

async function identity(server: Server, me: Me) {
  const key = await computerKey(server);
  // "may" and agent grants depend on the workspace. Compare device-wide
  // access only. The destination desk checks its own workspace permissions.
  const access = await digest([key, me.device_id, me.role, me.host_owner, me.workspaces?.slice().sort()]);
  return { key, access };
}

function available() {
  const host = window.__CHAUSAR__;
  return host ? availableComputers(servers.get().servers, host, privateOnly()) : [];
}

function eligible(server: Server) {
  return (
    !server.login &&
    savedUnchanged(servers.get()) &&
    loginStillSaved(server) &&
    available().some((s) => s.id === server.id && s.url === server.url && s.token === server.token)
  );
}

// Only a full authenticated desk may stand in for a computer. An expanded
// picker, a shared link and a dedicated chat cannot claim this window.
export function useComputerWindow(shared: boolean) {
  const server = useCurrentServer();
  const status = useStatus();
  const workspace = useWorkspace();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  useLayoutEffect(() => {
    const invoke = bridge();
    if (!invoke || shared || server.login) return;
    let live = true;
    let published = false;
    const clear = () => {
      live = false;
      if (published) void invoke("computer_window", { action: "clear" }).catch(() => {});
    };
    const reader = me.data;
    if (
      status.state !== "online" ||
      me.error ||
      !reader ||
      (reader.workspaces && !reader.workspaces.includes(workspace.id))
    )
      return;
    void identity(server, reader)
      .then((computer) => {
        if (!live || currentServer(servers.get()) !== server || !eligible(server)) return;
        published = true;
        return invoke("computer_window", { action: "bind", computer });
      })
      .catch(() => {});
    window.addEventListener("pagehide", clear);
    return () => {
      window.removeEventListener("pagehide", clear);
      clear();
    };
  }, [server, workspace.id, status, shared, me.data, me.error]);
}

export async function selectWindowComputer(key: string) {
  for (const server of available()) {
    if ((await computerKey(server)) === key && eligible(server)) return selectComputer(server);
  }
  return false;
}

// A fresh webview starts in recovery. Only its one-time native reservation
// may pick a saved login. A URL, reload or missing key leaves the chooser.
export async function takeComputerWindow() {
  const invoke = bridge();
  if (!invoke || !recovering() || currentServer(servers.get())) return;
  try {
    const key = await invoke("computer_window", { action: "take" });
    if (!key) return;
    if (typeof key === "string" && (await selectWindowComputer(key))) {
      go("/agents", { replace: true });
      return;
    }
    await invoke("computer_window", { action: "clear" });
  } catch {
    // The chooser is usable even if native window support is unavailable.
  }
}

let switching = false;
export function showComputer(server: Server, openHere: () => void) {
  const invoke = bridge();
  if (!invoke || server.login) return openHere();
  if (switching) return;
  const from = currentServer(servers.get());
  if (from?.url === server.url && from.token === server.token) return;
  const current = () => {
    const active = currentServer(servers.get());
    return active?.url === from?.url && active?.token === from?.token && eligible(server);
  };
  const open = async () => {
    if (!current()) throw Error();
    // Check the exact saved login again even if the other window is asleep.
    const response = await engineFetch(server.url, "/api/op/people.me", {
      method: "POST",
      headers: { authorization: "Bearer " + server.token, "content-type": "application/json" },
      body: "{}",
      cache: "no-store",
      signal: AbortSignal.timeout(6000),
    });
    const me: Me | undefined = response.ok && (await response.json()).ok;
    if (!me?.role || me.workspaces?.length === 0) throw Error();
    const computer = await identity(server, me);
    if (!current()) throw Error();
    const shown = await invoke("show_computer", { computer }).catch(() => false);
    if (shown !== true && current())
      toast({
        title: t("Could not bring that window forward."),
        action: {
          label: t("Open here"),
          run: () => {
            if (current()) openHere();
          },
        },
      });
  };
  switching = true;
  void open()
    .catch(() => toast(t("Could not open that computer. Check your connection and access, then try again.")))
    .finally(() => {
      switching = false;
    });
}
