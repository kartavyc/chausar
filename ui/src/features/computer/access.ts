import { useCallback, useEffect } from "react";
import { useOp } from "@/engine";

/** Window lists and OS permission changes do not emit workspace events. Check when the
 * picker opens and when returning from another app or System Settings. Never poll. */
function useRefresh(enabled: boolean, refetch: () => Promise<unknown>) {
  useEffect(() => {
    if (!enabled) return;
    const refresh = () => {
      void refetch();
    };
    refresh();
    window.addEventListener("focus", refresh);
    const show = () => {
      if (!document.hidden) refresh();
    };
    document.addEventListener("visibilitychange", show);
    return () => {
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", show);
    };
  }, [enabled, refetch]);
}
export function useAccess(refreshSessions?: () => Promise<unknown>) {
  const query = useOp("computer.status", {}, { topics: ["computer_control", "computer_apps", "devices"] });
  const { refetch } = query;
  // Window sharing has a separate copy of the host's permission problem.
  const check = useCallback(() => {
    void refreshSessions?.();
    return refetch();
  }, [refetch, refreshSessions]);
  useRefresh(true, check);
  return query;
}
export function useOpenApps(enabled = true) {
  const query = useOp("computer.apps", {}, { enabled, topics: ["computer_apps"] });
  useRefresh(enabled, query.refetch);
  return query;
}
