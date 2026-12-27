import { useEffect } from "react";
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
    return () => window.removeEventListener("focus", refresh);
  }, [enabled, refetch]);
}
export function useAccess() {
  const query = useOp("computer.status", {}, { topics: ["computer_control", "computer_apps", "devices"] });
  useRefresh(true, query.refetch);
  return query;
}
export function useOpenApps(enabled = true) {
  const query = useOp("computer.apps", {}, { enabled, topics: ["computer_apps"] });
  useRefresh(enabled, query.refetch);
  return query;
}
