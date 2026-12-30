import { useEffect, useState } from "react";
import { t } from "@/i18n";

export type Status = {
  current: string;
  enabled: boolean;
  external?: "nix" | "package" | "read_only" | "manual" | null;
  available: string | null;
  offer?: number | null;
  prepared: number | null;
  restart_later: boolean;
  automatic_checks?: { on: boolean; revision: number; download?: boolean } | null;
  downloading?: boolean;
  launch_failed?: boolean;
};
export type Request =
  | { action: "status" | "check" }
  | { action: "automatic_checks"; consent: { on: boolean; revision: number; download?: boolean } }
  | { action: "download"; version: string; offer?: number }
  | { action: "install" | "discard"; version: string; prepared: number };
type Shell = { core?: { invoke: (command: "desktop_update", args: Request) => Promise<Status> } };

export function updateBridge() {
  return (window.__TAURI__ as Shell | undefined)?.core?.invoke;
}

export function canSelfUpdate(status: Status) {
  return status.enabled && status.external == null;
}

export function watchUpdates(read: () => void) {
  read();
  // Returning from a system update or a permissions change only reads local state.
  window.addEventListener("focus", read);
  const listener = window.__TAURI__?.event?.listen?.("desktop-updates-changed", read);
  // An offer may arrive between reading the first snapshot and subscribing.
  void listener?.then(read).catch(() => undefined);
  return () => {
    window.removeEventListener("focus", read);
    void listener?.then((stop) => stop()).catch(() => undefined);
  };
}

// A local snapshot can invite review. Only Settings may request a check or installation.
export function useDesktopUpdateNotice() {
  const invoke = updateBridge();
  const [status, setStatus] = useState<Status>();
  useEffect(() => {
    if (!invoke) return;
    let closed = false;
    let last = 0;
    const stop = watchUpdates(async () => {
      if (closed) return;
      const read = ++last;
      let next: Status | undefined;
      try {
        next = await invoke("desktop_update", { action: "status" });
      } catch {
        // An older desktop or a closing window may not have update controls.
      }
      if (!closed && read === last) setStatus(next);
    });
    return () => {
      closed = true;
      stop();
    };
  }, [invoke]);
  if (!invoke || !status || !canSelfUpdate(status) || status.downloading) return;
  if (status.restart_later) return t("Update installed");
  if (!status.available) return;
  return status.prepared == null ? t("Review app update") : t("Update ready");
}
