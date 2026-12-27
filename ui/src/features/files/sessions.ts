import type { Terminal } from "@/contracts";
import { useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { useCan } from "@/shell/role";

export function useCanSeeSessions() {
  const can = useCan();
  return useHasAll(["terminals.list", "terminals.get"]) && can("terminals.list") && can("terminals.get");
}

/** Keep long-lived shells visible even after 200 shorter commands have finished.
 * The engine orders each list newest first. Live events refresh both reads. */
export function useSessions() {
  const enabled = useCanSeeSessions();
  const recent = useOp("terminals.list", { all: true }, { enabled, every: 15000 });
  const full = recent.data?.length === 200;
  const running = useOp("terminals.list", {}, { enabled: enabled && full, every: 15000 });
  const sessions = [...(recent.data ?? [])];
  const seen = new Set(sessions.map((x) => x.id));
  if (full) for (const active of running.data ?? []) if (!seen.has(active.id)) sessions.push(active);
  return { sessions, enabled, recent };
}
export function stateOf(session: Terminal) {
  const { state, exit_code } = session;
  if (state === "lost") return t("Interrupted");
  if (state === "stopped") return t("Stopped");
  if (state === "running") return t("Running");
  if (exit_code == null) return t("Finished");
  return exit_code === 0 ? t("Finished") : t("Exit code {code}", { code: exit_code });
}
export const terminalUrl = (s: Terminal) => {
  const q = new URLSearchParams({ terminal: s.id });
  if (s.cwd) q.set("path", s.cwd);
  return "/files?" + q;
};
