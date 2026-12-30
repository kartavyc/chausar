import { useEffect, useEffectEvent, useRef } from "react";
import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { dismissToast, toast } from "@/kit/toast";
import { prefs } from "@/kit/prefs";
import { canPickScreen } from "@/shell/screen-picker";
import { isMac } from "@/kit/format";
import { store, useStore } from "@/kit/store";
import type { Command } from "./feature";
import { go, usePlace } from "./router";

// A one-shot request, local to this window. A link, URL refresh or history
// entry can open the settings page, but never start an update check.
const device = "/settings/this-device";
const updates = store(null, { requested: false });
export function useUpdateMenuRequest() {
  return useStore(updates, (v) => v.requested);
}
export function takeUpdateMenuRequest() {
  if (!updates.get().requested) return false;
  updates.set({ requested: false });
  return true;
}

type MenuBridge = {
  webview?: { getCurrentWebview(): { label: string } };
  core?: { invoke(name: "desktop_menu", args: { available: Record<string, boolean> }): Promise<void> };
  event?: {
    listen(
      name: "app-menu",
      receive: (event: { payload: unknown }) => void,
      options: { target: string },
    ): Promise<() => void>;
  };
};

function bridge() {
  const api = window.__TAURI__ as MenuBridge | undefined;
  const label = api?.webview?.getCurrentWebview().label;
  if (!label || !/^main(-\d+)?$/.test(label) || !api?.core || !api.event?.listen) return;
  return { label, invoke: api.core.invoke, listen: api.event.listen };
}

// While recording a replacement, let the app receive even the native zoom keys.
const recording = store(null, { on: false });
export function useMenuKeyCapture(on: boolean) {
  useEffect(() => {
    if (!on || (!isMac && !canPickScreen())) return;
    recording.set({ on: true });
    return () => recording.set({ on: false });
  }, [on]);
}

function zoomKeys(capturing = false) {
  return { larger: !capturing, smaller: !capturing, reset: !capturing };
}

/** A paired owner or another local program is not the installed host. */
export function useLocalMacOwner() {
  const server = useCurrentServer();
  const me = useOp("people.me", {}).data;
  const host = window.__CHAUSAR__;
  return (
    isMac &&
    !!host &&
    host.url === server.url &&
    host.token === server.token &&
    ["localhost", "127.0.0.1", "[::1]"].includes(new URL(server.url).hostname) &&
    me?.role === "owner" &&
    !me.device_id
  );
}

const blocked = () =>
  document.hidden ||
  document.querySelector(
    '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"], [role="menu"][data-state="open"], [data-chat-recording]',
  );

/** Project only menu availability, never workspace data. The same authorized
 * commands as on screen are rechecked at selection, including after a role change. */
export function useDesktopMenu(commands: Command[]) {
  const { path, index, length } = usePlace();
  const hindi = useStore(prefs, (p) => p.language === "hi");
  const capturing = useStore(recording, (v) => v.on);
  const back = index > 0;
  const forward = index < length;
  const chat = commands.some((c) => c.id === "chat.new");
  const stopAgents = commands.some((c) => c.id === "agents.stop_all");
  const host = useLocalMacOwner();
  const workspace = useWorkspace().id;
  const context = useRef(0);
  const review = useRef<number | null>(null);
  useEffect(
    () => () => {
      context.current++;
      if (review.current != null) dismissToast(review.current);
      review.current = null;
    },
    [host, workspace, path, capturing],
  );
  const select = useEffectEvent((action: unknown) => {
    if (capturing || blocked()) return;
    if (action === "mac-review") {
      // Open has already brought the main window forward. Offer navigation
      // only when the local owner can still act in this exact workspace.
      if (!host || path === "/") return;
      const expected = context.current;
      review.current = toast({
        title: t("Review this workspace on Home"),
        about_key: "activity-review",
        action: {
          label: t("Go to Home"),
          run: () => {
            if (context.current === expected && !blocked()) go("/");
          },
        },
      });
      return;
    }
    // A label-targeted menu event may arrive after another desk took focus.
    // The activity panel's review invitation above can itself bring us forward.
    if (!document.hasFocus()) return;
    if (action === "win-undo" || action === "win-redo") {
      const target = document.activeElement;
      if (target instanceof HTMLElement && (target.isContentEditable || target.matches("input, textarea")))
        document.execCommand(action === "win-undo" ? "undo" : "redo");
      return;
    }
    if (action === "mac-home") return go("/");
    if (action === "mac-updates") {
      go(device);
      updates.set({ requested: true });
      return;
    }
    const run = (id: string) => {
      const command = commands.find((c) => c.id === id);
      if (command && (command.available?.() ?? true)) command.run({ go });
    };
    if (action === "mac-settings") run("settings");
    if (action === "mac-chat") run("chat.new");
    if (action === "mac-stop-agents") run("agents.stop_all");
    if (action === "mac-back" && back) run("back");
    if (action === "mac-forward" && forward) run("forward");
    if (action === "mac-keys") run("keys");
  });

  useEffect(() => {
    if (path !== device) takeUpdateMenuRequest();
  }, [path]);
  useEffect(() => {
    const shell = bridge();
    if (!shell) return;
    let closed = false;
    const stop = shell
      .listen(
        "app-menu",
        ({ payload }) => {
          if (!closed) select(payload);
        },
        { target: shell.label },
      )
      .catch(() => undefined);
    return () => {
      closed = true;
      takeUpdateMenuRequest();
      void stop.then((off) => off?.()).catch(() => {});
      void shell
        .invoke("desktop_menu", {
          available: {
            desk: false,
            new_chat: false,
            stop_agents: false,
            back: false,
            forward: false,
            hindi: false,
            recording: false,
            ...zoomKeys(),
          },
        })
        .catch(() => {});
    };
  }, []);
  useEffect(() => {
    const shell = bridge();
    if (!shell) return;
    const refresh = () => {
      const available = {
        desk: true,
        new_chat: chat,
        stop_agents: stopAgents,
        back,
        forward,
        hindi,
        recording: capturing,
        ...zoomKeys(capturing),
      };
      void shell.invoke("desktop_menu", { available }).catch(() => {
        // A background window or an older native shell.
      });
    };
    refresh();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [back, forward, chat, stopAgents, hindi, capturing]);
}
