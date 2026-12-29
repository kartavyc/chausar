import { useEffect, useEffectEvent, useState } from "react";
import { useCurrentServer } from "@/engine";
import { t } from "@/i18n";
import { toast } from "@/kit/toast";
import { hasVolatileDraft } from "./drafts";
import { takeDockTarget, rememberThread, type Target } from "./dock-target";
import { agentWindowId, dockWindow } from "./dock-window";

export function canLeaveChat(sending: boolean) {
  if (
    !sending &&
    !document.querySelector('[data-chat-recording],[data-draft-busy],[role="dialog"],[role="alertdialog"]')
  )
    return true;
  toast(t("Finish the current action in this window before switching chats."));
  return false;
}

export function canCloseAgentWindow(sending: boolean) {
  if (!canLeaveChat(sending)) return false;
  if (!hasVolatileDraft()) return true;
  toast(t("Finish the upload or resolve unsaved drafts before closing this window."));
  return false;
}

export function closeAgentWindow(sending: boolean) {
  if (canCloseAgentWindow(sending)) dockWindow({ action: "close" });
}

// Install once before an editor can take the draft lock. Keep the listener
// during reconnects and workspace changes, even while the dock is unmounted.
export async function guardNativeClose(closeDesk?: () => Promise<void>) {
  type Frame = {
    onCloseRequested: (handle: (event: { preventDefault(): void }) => void) => Promise<() => void>;
  };
  const native = window.__TAURI__ as { window?: { getCurrentWindow?: () => Frame } } | undefined;
  const frame = native?.window?.getCurrentWindow?.();
  if (!frame?.onCloseRequested) throw new Error(t("Could not close this window. Try again."));
  await frame.onCloseRequested((event) => {
    event.preventDefault();
    // The current composer marks a pending send with data-draft-busy.
    if (!closeDesk) return closeAgentWindow(false);
    // Setup and settings can have their own modal on a secondary desk.
    // They should not make an otherwise idle window impossible to close.
    const busy = document.querySelector("[data-chat-recording],[data-draft-busy]");
    if ((!busy && !hasVolatileDraft()) || canCloseAgentWindow(false)) void closeDesk();
  });
}

// Mounted under the authenticated server and scope keys. The shortcut dock
// never listens to a dedicated window's requests or adopts its selection.
export function useDedicatedChat(scope: string, sending: boolean) {
  const key = agentWindowId();
  const { token } = useCurrentServer();
  const [target, setTarget] = useState<Target | null>();
  const remember = (agent: string, chat: string) => {
    if (!key) return;
    rememberThread(key, chat);
    setTarget({ agent, chat });
  };
  const accept = useEffectEvent((next: Target | null) => {
    if (!next) {
      if (!target) setTarget(null);
      else toast(t("This chat is unavailable here. Check the active workspace."));
      return;
    }
    if (target && (!next.chat || target.chat === next.chat || !canLeaveChat(sending))) return;
    remember(next.agent, next.chat ?? "");
  });
  useEffect(() => {
    if (!key) return;
    let live = true;
    let latest = 0;
    const read = async (initial: boolean) => {
      const revision = ++latest;
      const current = () => live && latest === revision;
      const next = await takeDockTarget(key, scope, token, initial, current);
      if (current() && next !== undefined) accept(next);
    };
    // Attach first, then read the latest selection once. The webview may
    // already have been focused again before the listener was ready.
    let off: (() => void) | undefined;
    const start = async () => {
      try {
        off = await window.__TAURI__?.event?.listen?.("dock-shown", () => void read(false), {
          target: "compact-" + key,
        });
      } catch {
        if (live) toast(t("Could not change the agent dock. Try opening it again."));
      }
      if (live) void read(true);
      else off?.();
    };
    void start();
    return () => {
      live = false;
      off?.();
    };
  }, [key, scope, token]);
  return { key, target, remember };
}
