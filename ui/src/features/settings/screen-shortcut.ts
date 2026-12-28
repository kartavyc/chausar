import { useEffect, useState } from "react";
import { canPickScreen } from "@/shell/screen-picker";
import { isMac } from "@/kit";

export const defaultScreenShortcut = isMac ? "mod+alt+shift+s" : "alt+q";
export const screenShortcutName = "Ask about screen from any app";
type Status = { combo: string; enabled: boolean };
type Shell = { core?: { invoke: (command: string, args?: Partial<Status>) => Promise<Status> } };

function isStatus(value: unknown): value is Status {
  if (!value || typeof value !== "object") return false;
  const status = value as Partial<Status>;
  return typeof status.combo === "string" && typeof status.enabled === "boolean";
}

/** The desktop owns this device preference, including changes from the menu and other windows. */
export function useScreenShortcut() {
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const [status, setStatus] = useState<Status>();
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!canPickScreen() || !invoke) return;
    let closed = false;
    const accept = (value: unknown) => {
      if (!closed && isStatus(value)) setStatus(value);
    };
    const refresh = () => {
      if (!closed)
        void invoke("screen_shortcut")
          .then(accept)
          .catch(() => {});
    };
    const listener = window.__TAURI__?.event?.listen?.("screen-shortcut-changed", ({ payload }) => {
      accept(payload);
    });
    // Register the listener before the initial read so another window cannot change it in between.
    void (listener ?? Promise.resolve()).then(refresh, refresh);
    window.addEventListener("focus", refresh);
    return () => {
      closed = true;
      void listener?.then((off) => off()).catch(() => {});
      window.removeEventListener("focus", refresh);
    };
  }, [invoke]);

  const change = async (args: Partial<Status>) => {
    if (!invoke || !status || !canPickScreen()) return;
    setBusy(true);
    try {
      const next = await invoke("screen_shortcut", args);
      if (isStatus(next)) setStatus(next);
    } catch (reason) {
      // A failed release can leave the old keys claimed while the preference is off.
      await invoke("screen_shortcut")
        .then((value) => {
          if (isStatus(value)) setStatus(value);
        })
        .catch(() => {});
      throw reason;
    } finally {
      setBusy(false);
    }
  };

  return { status, busy, change };
}
